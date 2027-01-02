//! The assistant's timers on a hub without a broker, speaking through the fake tone
//! synthesiser: started by a satellite's sentence, read, cancelled, and said when done.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nidoo::assist::tts::tone::ToneLoader;
use nidoo::assist::tts::{Tts, TtsConfig};
use nidoo::config::Config;
use nidoo::http::router;
use nidoo::hub::Hub;
use nidoo_api::ConnectionStatus;
use nidoo_assist::view::AssistRequest;
use nidoo_core::command::Publish;
use reqwest::StatusCode;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

struct Rig {
    _dir: tempfile::TempDir,
    addr: SocketAddr,
    client: reqwest::Client,
    rx: mpsc::Receiver<Publish>,
    hub: Arc<Hub>,
}

impl Rig {
    fn url(&self, path: &str) -> String {
        format!("http://{}/api/v1{path}", self.addr)
    }

    async fn send(&self, m: reqwest::Method, path: &str, body: Value) -> (StatusCode, Value) {
        let r = self
            .client
            .request(m, self.url(path))
            .json(&body)
            .send()
            .await
            .unwrap();
        (r.status(), r.json().await.unwrap_or(Value::Null))
    }

    /// Uploads a model speaking French and makes it the house language.
    async fn make_tts_ready(&self) {
        let (_, v) = self
            .send(reqwest::Method::POST, "/assist/tts/uploads", json!({}))
            .await;
        let id = v["id"].as_str().unwrap().to_owned();
        let files: [(&str, &[u8]); 3] = [
            ("config.json", br#"{"languages":["fr"],"model_id":"M"}"#),
            ("tokenizer.json", b"{}"),
            ("model.q8.gguf", b"weights"),
        ];
        for (name, body) in files {
            let r = self
                .client
                .put(self.url(&format!("/assist/tts/uploads/{id}/files/{name}")))
                .body(body.to_vec())
                .send()
                .await
                .unwrap();
            assert_eq!(r.status(), StatusCode::NO_CONTENT);
        }
        let (s, m) = self
            .send(
                reqwest::Method::POST,
                &format!("/assist/tts/uploads/{id}/finish"),
                json!({}),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{m}");
        let (s, _) = self
            .send(
                reqwest::Method::PUT,
                "/assist/tts/languages/fr",
                json!({"model": m["id"]}),
            )
            .await;
        assert_eq!(s, StatusCode::OK);
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let st: Value = self
                .client
                .get(self.url("/assist/tts/status"))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            if st["languages"][0]["engine"]["state"] == "ready" {
                return;
            }
            assert!(Instant::now() < end, "never ready: {st}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// The messages published so far on `topic`.
    fn published(&mut self, topic: &str) -> Vec<Publish> {
        let mut out = Vec::new();
        while let Ok(p) = self.rx.try_recv() {
            if p.topic == topic {
                out.push(p);
            }
        }
        out
    }
}

/// A satellite as `nidoo-sound` announces it, allowed and connected, in `area`.
fn satellite(hub: &Hub, sid: &str, area: &str) {
    let device = format!("nidoo_sound_{sid}");
    for (component, object) in [
        ("number", "volume"),
        ("switch", "mute"),
        ("switch", "allowed"),
        ("binary_sensor", "connected"),
    ] {
        let mut config = json!({
            "name": object,
            "unique_id": format!("{device}_{object}"),
            "state_topic": format!("nidoo-sound/{sid}/{object}"),
            "payload_on": "ON",
            "payload_off": "OFF",
            "availability_topic": "nidoo-sound/status",
            "device": { "identifiers": [device], "name": sid },
        });
        if component != "binary_sensor" {
            config["command_topic"] = json!(format!("nidoo-sound/{sid}/{object}/set"));
        }
        hub.ingest(
            &format!("nidoo/{component}/{device}/{object}/config"),
            config.to_string().as_bytes(),
        );
        hub.ingest(
            &format!("nidoo/ui/{device}_{object}"),
            json!({ "area": area }).to_string().as_bytes(),
        );
    }
    hub.ingest(&format!("nidoo-sound/{sid}/allowed"), b"ON");
    hub.ingest(&format!("nidoo-sound/{sid}/connected"), b"ON");
}

/// A hub online with satellites `a` (kitchen) and `b` (office); speech set up when `tts`.
async fn rig(tts: bool) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel(256);
    let cfg = Config::default();
    let hub = Hub::new(&cfg, tx);
    hub.set_connection(ConnectionStatus::Online);
    hub.ingest(
        "nidoo/ui/_areas",
        br#"{"areas":[{"id":"kitchen","name":"Kitchen"},{"id":"office","name":"Office"}]}"#,
    );
    satellite(&hub, "a", "kitchen");
    satellite(&hub, "b", "office");
    if tts {
        hub.set_tts(Tts::start(TtsConfig {
            root: dir.path().join("tts"),
            hf_base: "http://127.0.0.1:1".to_owned(),
            loader: Arc::new(ToneLoader),
        }));
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(
        axum::serve(
            listener,
            router(hub.clone(), nidoo::setup::SetupCtx::inert()),
        )
        .into_future(),
    );
    let rig = Rig {
        _dir: dir,
        addr,
        client: reqwest::Client::new(),
        rx,
        hub,
    };
    if tts {
        rig.make_tts_ready().await;
    }
    rig
}

fn heard(sid: &str, s: &str) -> AssistRequest {
    AssistRequest {
        client: format!("satellite:{sid}"),
        text: Some(s.into()),
        reply: None,
        simulate: false,
        lang: None,
    }
}

async fn say(rig: &Rig, sid: &str, s: &str) -> String {
    rig.hub.assist(heard(sid, s)).await.expect("assist").reply
}

#[tokio::test]
async fn a_timer_without_speech_is_not_started() {
    let r = rig(false).await;
    assert_eq!(
        say(&r, "a", "mets un minuteur de 5 minutes").await,
        "Minuteur non lancé : la voix du hub n'est pas configurée."
    );
    assert_eq!(
        say(&r, "a", "combien de temps reste-t-il ?").await,
        "Aucun minuteur en cours."
    );
}

#[tokio::test]
async fn a_finished_timer_is_said_in_the_satellites_room() {
    let mut r = rig(true).await;
    r.make_tts_ready().await;
    r.published(nidoo::sound::SPEAK_TOPIC);
    assert_eq!(
        say(&r, "a", "minuteur 1 seconde").await,
        "Minuteur de 1 seconde lancé."
    );
    assert_eq!(
        say(&r, "b", "combien de temps reste-t-il ?").await,
        "Il reste 1 seconde."
    );
    let end = Instant::now() + Duration::from_secs(10);
    let spoken = loop {
        let spoken = r.published(nidoo::sound::SPEAK_TOPIC);
        if !spoken.is_empty() {
            break spoken;
        }
        assert!(Instant::now() < end, "the timer never rang");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let payload: Value = serde_json::from_str(&spoken[0].payload).unwrap();
    assert_eq!(payload["players"], json!(["a"]));
    assert_eq!(
        say(&r, "a", "combien de temps reste-t-il ?").await,
        "Aucun minuteur en cours."
    );
}

#[tokio::test]
async fn a_cancelled_timer_never_rings() {
    let mut r = rig(true).await;
    r.make_tts_ready().await;
    r.published(nidoo::sound::SPEAK_TOPIC);
    assert_eq!(
        say(&r, "b", "minuteur 2 secondes").await,
        "Minuteur de 2 secondes lancé."
    );
    assert_eq!(say(&r, "b", "annule le minuteur").await, "Minuteur annulé.");
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert!(r.published(nidoo::sound::SPEAK_TOPIC).is_empty());
    assert_eq!(
        say(&r, "b", "annule le minuteur").await,
        "Aucun minuteur en cours."
    );
}

#[tokio::test]
async fn the_time_is_told() {
    let r = rig(false).await;
    let reply = say(&r, "a", "quelle heure est-il ?").await;
    assert!(
        reply.starts_with("Il est ") && reply.contains(" h "),
        "{reply}"
    );
}
