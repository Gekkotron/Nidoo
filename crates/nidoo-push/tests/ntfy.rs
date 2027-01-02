//! The ntfy channel of `PushService`, against a local HTTP server standing in for ntfy.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::routing::post;
use futures_util::future::BoxFuture;
use nidoo_core::command::Publish;
use nidoo_push::Priority;
use nidoo_push::fcm::{FcmTransport, Outcome};
use nidoo_push::ntfy::{Ntfy, NtfySettings};
use nidoo_push::service::{PushService, PushSettings};
use serde_json::{Value, json};
use tokio::sync::mpsc;

const TOKEN: &str = "tk_secret_value";

#[derive(Clone, Debug)]
struct Post {
    path: String,
    headers: HeaderMap,
    body: String,
}

impl Post {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }
}

#[derive(Clone)]
struct Server {
    posts: Arc<Mutex<Vec<Post>>>,
    status: StatusCode,
    delay: Duration,
}

/// A server that records every POST and answers `status` after `delay`.
async fn server(status: StatusCode, delay: Duration) -> (String, Arc<Mutex<Vec<Post>>>) {
    let state = Server {
        posts: Arc::default(),
        status,
        delay,
    };
    let posts = state.posts.clone();
    let app = Router::new()
        .fallback(post(
            |State(s): State<Server>, uri: Uri, headers: HeaderMap, body: String| async move {
                s.posts.lock().unwrap().push(Post {
                    path: uri.path().to_owned(),
                    headers,
                    body,
                });
                tokio::time::sleep(s.delay).await;
                s.status
            },
        ))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, posts)
}

async fn ok_server() -> (String, Arc<Mutex<Vec<Post>>>) {
    server(StatusCode::OK, Duration::ZERO).await
}

fn config(url: &str) -> NtfySettings {
    NtfySettings {
        url: url.to_owned(),
        topic: "house".to_owned(),
        token: Some(TOKEN.to_owned()),
        ..NtfySettings::default()
    }
}

#[derive(Default)]
struct FakeFcm {
    sent: Mutex<Vec<String>>,
    fail: bool,
}

impl FcmTransport for FakeFcm {
    fn send<'a>(
        &'a self,
        _token: &'a str,
        data: &'a BTreeMap<String, String>,
        _priority: Priority,
        _ttl: u32,
    ) -> BoxFuture<'a, Outcome> {
        self.sent.lock().unwrap().push(data["id"].clone());
        let outcome = if self.fail {
            Outcome::Transient("down".into())
        } else {
            Outcome::Sent
        };
        Box::pin(async move { outcome })
    }
}

fn clock() -> u64 {
    1_700_000_000
}

fn service(
    settings: Option<NtfySettings>,
    fcm: Option<Arc<FakeFcm>>,
) -> (Arc<PushService>, mpsc::Receiver<Publish>) {
    let (tx, rx) = mpsc::channel(256);
    let ntfy = settings.and_then(|s| {
        // Stands in for the hub's media proxy: Frigate media of one origin only.
        Ntfy::new(s, Duration::from_millis(500)).map(|n| {
            n.with_media(Box::new(|url: &str| {
                url.starts_with("http://frigate:5000/")
                    .then(|| format!("/api/v1/media?url={url}"))
            }))
        })
    });
    let fcm = fcm.map(|f| f as Arc<dyn FcmTransport>);
    let settings = PushSettings {
        prefix: "nidoo/push".into(),
        retry_interval: 60,
        max_retries: 10,
        history_size: 100,
        history_days: 7,
    };
    (PushService::with_ntfy(settings, tx, fcm, ntfy, clock), rx)
}

fn alert(extra: Value) -> Value {
    let mut base = json!({"v": 1, "id": "a1", "title": "Washer", "body": "Done"});
    for (k, v) in extra.as_object().unwrap() {
        base[k] = v.clone();
    }
    base
}

async fn wait_for(posts: &Mutex<Vec<Post>>, n: usize) -> Vec<Post> {
    for _ in 0..200 {
        if posts.lock().unwrap().len() >= n {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let got = posts.lock().unwrap().clone();
    assert_eq!(got.len(), n, "posts: {got:?}");
    got
}

/// Nothing else is on its way.
async fn quiet(posts: &Mutex<Vec<Post>>, n: usize) {
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(posts.lock().unwrap().len(), n);
}

#[tokio::test]
async fn an_alarm_posts_title_body_priority_and_token_without_fcm() {
    let (url, posts) = ok_server().await;
    let (svc, _rx) = service(Some(config(&url)), None);
    svc.submit(
        "alarm",
        &alert(
            json!({"title": "Alarm", "body": "Front door", "channel": "alarm",
                      "severity": "critical"}),
        ),
    )
    .unwrap();
    let p = wait_for(&posts, 1).await.remove(0);
    assert_eq!(p.path, "/house");
    assert_eq!(p.header("x-title"), Some("Alarm"));
    assert_eq!(p.body, "Front door");
    assert_eq!(p.header("x-priority"), Some("5"));
    assert_eq!(p.header("x-tags"), Some("rotating_light"));
    assert_eq!(p.header("x-sequence-id"), Some("a1"));
    assert_eq!(p.header("authorization"), Some("Bearer tk_secret_value"));
    assert_eq!(p.header("x-attach"), None);
    assert_eq!(p.header("x-click"), None);
}

#[tokio::test]
async fn priority_follows_severity_channel_and_silent() {
    let (url, posts) = ok_server().await;
    let (svc, _rx) = service(Some(config(&url)), None);
    let cases = [
        (json!({"id": "info"}), "3"),
        (json!({"id": "warn", "severity": "warning"}), "4"),
        (json!({"id": "crit", "severity": "critical"}), "5"),
        (json!({"id": "cam", "channel": "camera"}), "4"),
        (json!({"id": "armed", "channel": "alarm"}), "5"),
        (
            json!({"id": "quiet", "channel": "alarm", "silent": true}),
            "2",
        ),
    ];
    for (extra, _) in &cases {
        svc.submit("flow", &alert(extra.clone())).unwrap();
    }
    let got = wait_for(&posts, cases.len()).await;
    for (p, (extra, want)) in got.iter().zip(&cases) {
        assert_eq!(p.header("x-priority"), Some(*want), "{extra}");
    }
}

#[tokio::test]
async fn a_non_ascii_title_is_rfc_2047_encoded_and_a_long_body_is_cut() {
    let (url, posts) = ok_server().await;
    let (svc, _rx) = service(Some(config(&url)), None);
    svc.submit(
        "flow",
        &alert(json!({"title": "Lave-linge terminé", "body": "é".repeat(4000)})),
    )
    .unwrap();
    let p = wait_for(&posts, 1).await.remove(0);
    // base64 of "Lave-linge terminé"
    assert_eq!(
        p.header("x-title"),
        Some("=?UTF-8?B?TGF2ZS1saW5nZSB0ZXJtaW7DqQ==?=")
    );
    assert!(p.body.len() <= 4096);
    assert!(p.body.ends_with('…'));
}

#[tokio::test]
async fn an_update_keeps_the_sequence_id_and_a_cancel_sends_nothing() {
    let (url, posts) = ok_server().await;
    let (svc, _rx) = service(Some(config(&url)), None);
    svc.submit("frigate", &alert(json!({"id": "frigate-17.5-ab"})))
        .unwrap();
    svc.submit(
        "frigate",
        &json!({"v": 1, "id": "frigate-17.5-ab", "cancel": true}),
    )
    .unwrap();
    let p = wait_for(&posts, 1).await.remove(0);
    assert_eq!(p.header("x-sequence-id"), Some("frigate-17_5-ab"));
    quiet(&posts, 1).await;
}

/// Switches one kind on.
type Pick = fn(&mut NtfySettings);

#[tokio::test]
async fn only_the_chosen_kinds_are_sent() {
    let (url, posts) = ok_server().await;
    let only = |f: Pick| {
        let mut s = config(&url);
        (s.alarm, s.camera, s.flow, s.device_health) = (false, false, false, false);
        f(&mut s);
        s
    };
    let send_all = |svc: &Arc<PushService>| {
        for (source, extra) in [
            ("alarm", json!({"id": "alarm", "channel": "alarm"})),
            ("frigate", json!({"id": "camera", "channel": "camera"})),
            ("flow", json!({"id": "flow"})),
            ("system", json!({"id": "health", "channel": "system"})),
        ] {
            svc.submit(source, &alert(extra)).unwrap();
        }
    };
    let cases: [(Pick, &str); 4] = [
        (|s| s.alarm = true, "alarm"),
        (|s| s.camera = true, "camera"),
        (|s| s.flow = true, "flow"),
        (|s| s.device_health = true, "health"),
    ];
    for (i, (pick, want)) in cases.into_iter().enumerate() {
        let (svc, _rx) = service(Some(only(pick)), None);
        send_all(&svc);
        let got = wait_for(&posts, i + 1).await;
        assert_eq!(got[i].header("x-sequence-id"), Some(want));
        quiet(&posts, i + 1).await;
    }
}

#[tokio::test]
async fn unset_ntfy_sends_nothing() {
    let (url, posts) = ok_server().await;
    for settings in [
        None,
        Some(NtfySettings {
            topic: String::new(),
            ..config(&url)
        }),
        Some(NtfySettings {
            url: String::new(),
            ..config(&url)
        }),
    ] {
        let (svc, _rx) = service(settings, None);
        svc.submit("flow", &alert(json!({}))).unwrap();
    }
    quiet(&posts, 0).await;
}

#[tokio::test]
async fn attach_and_click_need_a_hub_address() {
    let (url, posts) = ok_server().await;
    let snapshot = json!({"channel": "camera",
        "image_url": "http://frigate:5000/api/events/1/snapshot.jpg"});

    // No hub address: the LAN snapshot address is never sent.
    let (svc, _rx) = service(Some(config(&url)), None);
    svc.submit("frigate", &alert(snapshot.clone())).unwrap();
    let p = wait_for(&posts, 1).await.remove(0);
    assert_eq!(p.header("x-attach"), None);
    assert_eq!(p.header("x-click"), None);

    let mut settings = config(&url);
    settings.hub_url = Some("https://home.example/".to_owned());
    let (svc, _rx) = service(Some(settings.clone()), None);
    svc.submit("frigate", &alert(snapshot)).unwrap();
    let p = wait_for(&posts, 2).await.remove(1);
    assert_eq!(
        p.header("x-attach"),
        Some("https://home.example/api/v1/media?url=http://frigate:5000/api/events/1/snapshot.jpg")
    );
    assert_eq!(p.header("x-click"), Some("https://home.example"));

    // A picture the hub does not serve is not attached.
    svc.submit(
        "flow",
        &alert(json!({"image_url": "http://192.168.1.9/x.jpg"})),
    )
    .unwrap();
    let p = wait_for(&posts, 3).await.remove(2);
    assert_eq!(p.header("x-attach"), None);
}

/// Registers one phone and lets the FCM side finish its first sync (2 s settle).
async fn ready(svc: &Arc<PushService>) {
    svc.on_connected();
    svc.on_message("nidoo/push/tokens/p1", br#"{"token":"tok-1"}"#, true);
    svc.on_subscribed();
    tokio::time::sleep(Duration::from_millis(2100)).await;
}

#[tokio::test]
async fn an_ntfy_failure_or_hang_does_not_stop_fcm() {
    for (status, delay) in [
        (StatusCode::INTERNAL_SERVER_ERROR, Duration::ZERO),
        (StatusCode::OK, Duration::from_secs(30)),
    ] {
        let (url, posts) = server(status, delay).await;
        let fcm = Arc::new(FakeFcm::default());
        let (svc, _rx) = service(Some(config(&url)), Some(fcm.clone()));
        ready(&svc).await;
        svc.submit("flow", &alert(json!({}))).unwrap();
        svc.submit("flow", &alert(json!({"id": "a2"}))).unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(*fcm.sent.lock().unwrap(), ["a1", "a2"]);
        // The second send follows once the first fails or times out (500 ms here).
        wait_for(&posts, 2).await;
    }
}

#[tokio::test]
async fn an_fcm_failure_does_not_stop_ntfy() {
    let (url, posts) = ok_server().await;
    let fcm = Arc::new(FakeFcm {
        fail: true,
        ..FakeFcm::default()
    });
    let (svc, _rx) = service(Some(config(&url)), Some(fcm.clone()));
    ready(&svc).await;
    svc.submit("flow", &alert(json!({}))).unwrap();
    wait_for(&posts, 1).await;
}

#[test]
fn debug_never_shows_the_token_or_topic() {
    let shown = format!("{:?}", config("http://ntfy.example"));
    assert!(!shown.contains(TOKEN), "{shown}");
    assert!(!shown.contains("house"), "{shown}");
}
