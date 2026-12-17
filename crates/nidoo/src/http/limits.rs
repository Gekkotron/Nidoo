//! A guard for the JSON API: a time limit per request and a cap on concurrent requests.
//!
//! Over the cap a request is refused at once (no queue); a request that runs past the time
//! limit is cut. Both answer `503` with the usual `{"error": ...}` body.
//!
//! A big upload that skips the guard (a flow file) goes through its own lane instead: one at a
//! time, and its body must arrive in time; the work after it is not timed.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{FromRequest, OriginalUri};
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header::RETRY_AFTER};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::MethodRouter;
use tokio::sync::Semaphore;

use super::api::HttpError;

/// The limits applied to the API.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// How long one request may run.
    pub time: Duration,
    /// How many requests may run at once.
    pub concurrent: usize,
    /// How long a flow file may take to arrive at `POST /flow-files/import`.
    pub flow_file_time: Duration,
    /// How many `/ws` streams may be open at once.
    pub ws_clients: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            time: Duration::from_secs(30),
            concurrent: 64,
            flow_file_time: Duration::from_secs(300),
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

/// The path the client asked for, before any nesting stripped it.
fn original_path(req: &Request) -> String {
    req.extensions()
        .get::<OriginalUri>()
        .map_or_else(|| req.uri().path(), |original| original.0.path())
        .to_owned()
}

async fn run(State(state): State<GuardState>, req: Request, next: Next) -> Response {
    let path = original_path(&req);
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

#[derive(Clone)]
struct LaneState {
    permit: Arc<Semaphore>,
    read_time: Duration,
}

/// Run `route` one request at a time, its body read in full within `read_time` before the
/// handler starts. A second request while one runs is refused at once with `503`; a body that
/// is still arriving after `read_time` is cut with `503` and frees the lane. The handler's own
/// work is not timed. The body cap is the route's `DefaultBodyLimit`, layered over this one.
///
/// For a big upload that the guard skips: without the lane, a few of them at once, or slow
/// ones that never finish, would each hold a large body in memory.
pub(super) fn one_at_a_time<S: Clone + Send + Sync + 'static>(
    route: MethodRouter<S>,
    read_time: Duration,
) -> MethodRouter<S> {
    let state = LaneState {
        permit: Arc::new(Semaphore::new(1)),
        read_time,
    };
    route.layer(from_fn_with_state(state, lane))
}

async fn lane(State(state): State<LaneState>, req: Request, next: Next) -> Response {
    let path = original_path(&req);
    let Ok(_permit) = state.permit.try_acquire() else {
        tracing::warn!(%path, limit = "one at a time", "upload refused: another one is running");
        return refused(BUSY);
    };
    let (parts, body) = req.into_parts();
    // `Bytes` reads under the route's `DefaultBodyLimit`, which travels in the extensions.
    let head = Request::from_parts(parts.clone(), body);
    let bytes = match tokio::time::timeout(state.read_time, Bytes::from_request(head, &())).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(rejection)) => {
            return HttpError::new(rejection.status(), rejection.body_text()).into_response();
        }
        Err(_) => {
            tracing::warn!(%path, limit = "upload time", "upload cut: its body came too slowly");
            return refused(TOO_LONG);
        }
    };
    next.run(Request::from_parts(parts, Body::from(bytes)))
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::DefaultBodyLimit;
    use axum::routing::{get, post};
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

    /// Serve one `/upload` route in a lane whose bodies must arrive within `read_ms` and weigh
    /// at most 16 bytes. The handler answers the body's length; a body of `wait` holds it until
    /// `release`, a body of `slow` keeps it busy for 300 ms. `entered` fires as it starts.
    async fn serve_lane(read_ms: u64) -> (String, Arc<Notify>, Arc<Notify>) {
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let (e, r) = (entered.clone(), release.clone());
        let upload = post(move |body: String| {
            let (e, r) = (e.clone(), r.clone());
            async move {
                e.notify_one();
                match body.as_str() {
                    "wait" => r.notified().await,
                    "slow" => tokio::time::sleep(Duration::from_millis(300)).await,
                    _ => {}
                }
                body.len().to_string()
            }
        });
        let route =
            one_at_a_time(upload, Duration::from_millis(read_ms)).layer(DefaultBodyLimit::max(16));
        let app = Router::new().route("/upload", route);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), entered, release)
    }

    async fn upload(base: &str, body: &'static str) -> reqwest::Response {
        reqwest::Client::new()
            .post(format!("{base}/upload"))
            .body(body)
            .send()
            .await
            .unwrap()
    }

    /// Send the head of an upload of 10 bytes and only 2 of them, then wait for the answer.
    async fn half_an_upload(base: &str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let addr = base.trim_start_matches("http://");
        let mut sock = tokio::net::TcpStream::connect(addr).await.unwrap();
        sock.write_all(b"POST /upload HTTP/1.1\r\nHost: x\r\nContent-Length: 10\r\n\r\nab")
            .await
            .unwrap();
        let mut answer = Vec::new();
        let mut buf = [0u8; 1024];
        while !String::from_utf8_lossy(&answer).contains("}") {
            let n = sock.read(&mut buf).await.unwrap();
            if n == 0 {
                break;
            }
            answer.extend_from_slice(&buf[..n]);
        }
        String::from_utf8_lossy(&answer).into_owned()
    }

    #[tokio::test]
    async fn a_second_upload_is_refused_while_one_runs() {
        let (base, entered, release) = serve_lane(30_000).await;
        let first = tokio::spawn({
            let base = base.clone();
            async move { upload(&base, "wait").await }
        });
        entered.notified().await;
        let resp = tokio::time::timeout(Duration::from_secs(1), upload(&base, "abc"))
            .await
            .expect("a refused upload answers at once");
        assert_503(resp, BUSY).await;
        release.notify_one();
        assert_eq!(first.await.unwrap().text().await.unwrap(), "4");
        let resp = upload(&base, "abc").await;
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.text().await.unwrap(), "3");
    }

    #[tokio::test]
    async fn an_upload_that_stalls_is_cut_and_frees_the_lane() {
        let (base, _, _) = serve_lane(200).await;
        let start = std::time::Instant::now();
        let answer = tokio::time::timeout(Duration::from_secs(5), half_an_upload(&base))
            .await
            .expect("a stalled upload is cut");
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
        assert!(answer.contains(TOO_LONG), "{answer}");
        let resp = upload(&base, "abc").await;
        assert_eq!(resp.status(), 200);
    }

    #[tokio::test]
    async fn only_the_upload_is_timed_not_the_work_after_it() {
        let (base, _, _) = serve_lane(100).await;
        let resp = upload(&base, "slow").await;
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.text().await.unwrap(), "4");
    }

    #[tokio::test]
    async fn an_upload_over_the_body_limit_is_413_and_frees_the_lane() {
        let (base, _, _) = serve_lane(30_000).await;
        let resp = upload(&base, "seventeen bytes!!").await;
        assert_eq!(resp.status(), 413);
        let resp = upload(&base, "abc").await;
        assert_eq!(resp.status(), 200);
    }

    #[test]
    fn the_defaults() {
        let l = Limits::default();
        assert_eq!(l.time, Duration::from_secs(30));
        assert_eq!(l.concurrent, 64);
        assert_eq!(l.flow_file_time, Duration::from_secs(300));
        assert_eq!(BODY_LIMIT, 2 * 1024 * 1024);
    }
}
