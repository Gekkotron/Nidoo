//! The speech input routes under `/api/v1/assist/stt`.

use std::net::SocketAddr;

use nidoo::assist::stt::Stt;
use nidoo::config::Config;
use nidoo::http::router;
use nidoo::hub::Hub;
use reqwest::StatusCode;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

struct Rig {
    _dir: tempfile::TempDir,
    addr: SocketAddr,
    client: reqwest::Client,
}

impl Rig {
    fn url(&self, path: &str) -> String {
        format!("http://{}/api/v1/assist/stt{path}", self.addr)
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> (StatusCode, Value) {
        let resp = req.send().await.unwrap();
        let status = resp.status();
        let text = resp.text().await.unwrap();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.send(self.client.get(self.url(path))).await
    }
}

async fn rig(with_stt: bool) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (tx, _rx) = mpsc::channel(8);
    let hub = Hub::new(&Config::default(), tx);
    if with_stt {
        hub.set_stt(Stt::start(dir.path().join("stt")));
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, router(hub, nidoo::setup::SetupCtx::inert())).into_future());
    Rig {
        _dir: dir,
        addr,
        client: reqwest::Client::new(),
    }
}

#[tokio::test]
async fn status_without_model() {
    let r = rig(true).await;
    let (s, v) = r.get("/status").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["installed"], false);
    assert_eq!(v["hasKey"], false);
    assert_eq!(v["portInUse"], 4960);
    assert_eq!(
        v["settings"],
        json!({"threads": 4, "gain": 4.0, "port": 4960, "listenMarginMs": 300})
    );
    assert_eq!(v["engine"]["state"], "no_model");
}

#[tokio::test]
async fn put_settings_422() {
    let r = rig(true).await;
    let bad = json!({"threads": 0, "gain": 4.0, "port": 4960, "listenMarginMs": 300});
    let (s, v) = r.send(r.client.put(r.url("/settings")).json(&bad)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let good = json!({"threads": 2, "gain": 6.0, "port": 5000, "listenMarginMs": 500});
    let (s, v) = r.send(r.client.put(r.url("/settings")).json(&good)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["settings"], good);
    assert_eq!(v["portInUse"], 4960, "a new port applies after a restart");
}

#[tokio::test]
async fn the_key_is_shown_only_when_made() {
    // Anyone on the network can call the API: a key that could be read back would let any
    // device greet the boards and open their microphones.
    let r = rig(true).await;
    let (s, v) = r.send(r.client.post(r.url("/key"))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let key = v["key"].as_str().unwrap().to_owned();
    assert_eq!(key.len(), 64);
    let (s, v) = r.get("/key").await;
    assert_ne!(s, StatusCode::OK, "{v}");
    assert!(!v.to_string().contains(&key));
    let (_, status) = r.get("/status").await;
    assert_eq!(status["hasKey"], true);
    assert!(!status.to_string().contains(&key));
}

/// The key file on disk, to check a refused rotation left it alone.
fn key_on_disk(r: &Rig) -> String {
    std::fs::read_to_string(r._dir.path().join("stt").join("key")).unwrap()
}

#[tokio::test]
async fn replacing_the_key_needs_the_current_one() {
    // Anyone on the network can call the API: a rotation without the current key would cut
    // every satellite off and hand the caller a key to forge speech with.
    let r = rig(true).await;
    let (s, v) = r.send(r.client.post(r.url("/key"))).await;
    assert_eq!(s, StatusCode::OK, "the first key needs nothing: {v}");
    let first = v["key"].as_str().unwrap().to_owned();
    assert_eq!(key_on_disk(&r), first);

    let other = "ab".repeat(32);
    for req in [
        r.client.post(r.url("/key")),
        r.client.post(r.url("/key")).json(&json!({})),
        r.client.post(r.url("/key")).json(&json!({"current": null})),
        r.client
            .post(r.url("/key"))
            .json(&json!({"current": other})),
        r.client
            .post(r.url("/key"))
            .json(&json!({"current": "not hex"})),
    ] {
        let (s, v) = r.send(req).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
        assert!(!v.to_string().contains(&first));
        assert_eq!(
            key_on_disk(&r),
            first,
            "a refused call leaves the key alone"
        );
    }

    let (s, v) = r
        .send(
            r.client
                .post(r.url("/key"))
                .json(&json!({"current": first})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let second = v["key"].as_str().unwrap().to_owned();
    assert_eq!(second.len(), 64);
    assert_ne!(second, first);
    assert_eq!(key_on_disk(&r), second);

    // The key is matched whatever its case, as satellites read it.
    let (s, v) = r
        .send(
            r.client
                .post(r.url("/key"))
                .json(&json!({"current": second.to_uppercase()})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

#[tokio::test]
async fn a_bad_body_is_refused_before_the_first_key() {
    let r = rig(true).await;
    let (s, v) = r
        .send(
            r.client
                .post(r.url("/key"))
                .header("content-type", "application/json")
                .body("{"),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (_, status) = r.get("/status").await;
    assert_eq!(status["hasKey"], false);
}

#[tokio::test]
async fn cancel_without_download_is_404() {
    let r = rig(true).await;
    let (s, _) = r.send(r.client.delete(r.url("/download"))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn hub_without_stt_answers_409() {
    let r = rig(false).await;
    let (s, v) = r.get("/status").await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["error"], "speech input is not set up on this hub");
}
