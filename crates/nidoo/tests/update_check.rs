//! The release check against a local stub of GitHub's `releases/latest`. No test reaches the
//! real network.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use nidoo::config::Config;
use nidoo::hub::Hub;
use nidoo::system::update::{Endpoints, spawn_with};
use nidoo_api::ReleaseView;
use nidoo_core::command::Publish;
use tokio::net::TcpListener;
use tokio::sync::mpsc;

/// What the stub answers and how often it was asked.
struct Stub {
    status: StatusCode,
    body: &'static str,
    calls: AtomicUsize,
}

async fn latest(State(s): State<Arc<Stub>>) -> Response {
    s.calls.fetch_add(1, Ordering::SeqCst);
    (s.status, [("content-type", "application/json")], s.body).into_response()
}

async fn serve_stub(status: StatusCode, body: &'static str) -> (Arc<Stub>, Endpoints) {
    let stub = Arc::new(Stub {
        status,
        body,
        calls: AtomicUsize::new(0),
    });
    let app = Router::new()
        .route("/releases/latest", get(latest))
        .with_state(Arc::clone(&stub));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (
        stub,
        Endpoints {
            latest_release: format!("{base}/releases/latest"),
        },
    )
}

fn hub(update_check: bool) -> Arc<Hub> {
    let mut cfg = Config::default();
    cfg.system.update_check = update_check;
    let (tx, _rx) = mpsc::channel::<Publish>(8);
    Hub::new(&cfg, tx)
}

/// Polls the hub's view until `done` holds, for up to five seconds.
async fn view_once(hub: &Hub, done: impl Fn(&ReleaseView) -> bool) -> ReleaseView {
    for _ in 0..100 {
        let view = hub.release_view();
        if done(&view) {
            return view;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    hub.release_view()
}

const NEWER: &str =
    r#"{"tag_name":"v99.0.0","html_url":"https://example.test/r/v99.0.0","name":"v99.0.0"}"#;

#[tokio::test]
async fn a_newer_release_is_available() {
    let (stub, endpoints) = serve_stub(StatusCode::OK, NEWER).await;
    let hub = hub(true);
    let task = spawn_with(&hub, endpoints, Duration::ZERO, Duration::from_secs(3600));
    let view = view_once(&hub, |v| v.checked_at.is_some()).await;
    task.abort();
    assert_eq!(view.current, env!("CARGO_PKG_VERSION"));
    assert!(view.enabled);
    assert_eq!(view.latest.as_deref(), Some("99.0.0"));
    assert!(view.available, "{view:?}");
    assert_eq!(view.url.as_deref(), Some("https://example.test/r/v99.0.0"));
    assert_eq!(view.error, None);
    assert_eq!(stub.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_same_version_is_not_an_update() {
    let body: &'static str = Box::leak(
        format!(
            r#"{{"tag_name":"v{}","html_url":"https://example.test/r"}}"#,
            env!("CARGO_PKG_VERSION")
        )
        .into_boxed_str(),
    );
    let (_stub, endpoints) = serve_stub(StatusCode::OK, body).await;
    let hub = hub(true);
    let task = spawn_with(&hub, endpoints, Duration::ZERO, Duration::from_secs(3600));
    let view = view_once(&hub, |v| v.checked_at.is_some()).await;
    task.abort();
    assert_eq!(view.latest.as_deref(), Some(env!("CARGO_PKG_VERSION")));
    assert!(!view.available);
}

#[tokio::test]
async fn a_refused_check_keeps_no_update_and_says_why() {
    // GitHub's answer to an unauthenticated client past its hourly quota.
    let (_stub, endpoints) = serve_stub(
        StatusCode::FORBIDDEN,
        r#"{"message":"API rate limit exceeded"}"#,
    )
    .await;
    let hub = hub(true);
    let task = spawn_with(&hub, endpoints, Duration::ZERO, Duration::from_secs(3600));
    let view = view_once(&hub, |v| v.checked_at.is_some()).await;
    task.abort();
    assert!(!view.available);
    assert_eq!(view.latest, None);
    let error = view.error.expect("an error");
    assert!(error.contains("403"), "{error}");
}

#[tokio::test]
async fn nothing_leaves_while_the_check_is_off() {
    let (stub, endpoints) = serve_stub(StatusCode::OK, NEWER).await;
    let hub = hub(false);
    let task = spawn_with(&hub, endpoints, Duration::ZERO, Duration::from_millis(50));
    tokio::time::sleep(Duration::from_millis(300)).await;
    task.abort();
    assert_eq!(stub.calls.load(Ordering::SeqCst), 0);
    let view = hub.release_view();
    assert!(!view.enabled);
    assert!(!view.available);
    assert_eq!(view.checked_at, None);
}
