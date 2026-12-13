//! `GET /api/v1/setup/broker` against a hub with and without the connect-log tracker.

use std::net::SocketAddr;
use std::sync::Arc;

use nidoo::broker::BrokerClients;
use nidoo::config::Config;
use nidoo::http::router;
use nidoo::hub::Hub;
use nidoo::setup::bundled::{BUNDLED_FILE, Bundled};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::mpsc;

fn bundled() -> Bundled {
    Bundled {
        mqtt_user: "nidoo".to_owned(),
        mqtt_password: "hub-secret-pw".to_owned(),
        db_user: "nidoo".to_owned(),
        db_password: "db-secret-pw".to_owned(),
        db_name: "nidoo".to_owned(),
        app_mqtt_user: Some("nidoo-app".to_owned()),
        app_mqtt_password: Some("app-secret-pw".to_owned()),
        logins: [
            ("nidoo-sound", "s1"),
            ("nidoo-frigate", "s2"),
            ("nidoo-z2m", "s3"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect(),
        pending_mqtt_password: None,
        pending_since: None,
        app_flows_denied: false,
    }
}

async fn serve(hub: Arc<Hub>) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, router(hub, nidoo::setup::SetupCtx::inert())).into_future());
    addr
}

async fn get(addr: SocketAddr) -> (String, Value) {
    let text = reqwest::get(format!("http://{addr}/api/v1/setup/broker"))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let json = serde_json::from_str(&text).unwrap();
    (text, json)
}

#[tokio::test]
async fn without_a_tracker_the_view_is_empty() {
    let (tx, _rx) = mpsc::channel(8);
    let hub = Hub::new(&Config::default(), tx);
    let (_, v) = get(serve(hub).await).await;
    assert_eq!(v["bundled"], false);
    assert_eq!(v["log_seen"], false);
    assert!(v["watching_since"].is_null());
    assert_eq!(v["shared"].as_array().unwrap().len(), 0);
    assert_eq!(v["logins"].as_array().unwrap().len(), 0);
    assert!(v["rotation"].is_null());
}

#[tokio::test]
async fn a_tracker_lists_the_clients_on_the_hub_login() {
    let dir = tempfile::tempdir().unwrap();
    let mut b = bundled();
    b.pending_since = Some(42);
    b.pending_mqtt_password = Some("next-secret-pw".to_owned());
    std::fs::write(
        dir.path().join(BUNDLED_FILE),
        serde_json::to_vec(&b).unwrap(),
    )
    .unwrap();
    let (tx, _rx) = mpsc::channel(8);
    let hub = Hub::new(&Config::default(), tx);
    let clients = Arc::new(BrokerClients::load(dir.path(), "nidoo", "nidoo", 7));
    hub.set_broker_clients(Arc::clone(&clients));
    clients
        .on_line("New client connected from 10.0.0.2:4000 as zigbee2mqtt (p2, c1, k60, u'nidoo').");
    clients
        .on_line("New client connected from 10.0.0.3:4001 as sound (p2, c1, k60, u'nidoo-sound').");
    let (text, v) = get(serve(hub).await).await;
    assert_eq!(v["bundled"], true);
    assert_eq!(v["watching_since"], 7);
    assert_eq!(v["log_seen"], true);
    let shared = v["shared"].as_array().unwrap();
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0]["client_id"], "zigbee2mqtt");
    assert_eq!(shared[0]["address"], "10.0.0.2");
    assert_eq!(
        v["logins"],
        serde_json::json!(["nidoo-app", "nidoo-frigate", "nidoo-sound", "nidoo-z2m"])
    );
    assert_eq!(v["rotation"]["since"], 42);
    assert!(!text.contains("password"), "{text}");
    assert!(!text.contains("secret"), "{text}");
}

mod rotation {
    use std::path::Path;
    use std::sync::atomic::AtomicUsize;

    use nidoo::config::MqttConfig;
    use nidoo::setup::bundled::{load, passwd_path};
    use nidoo::setup::sections::Sections;
    use nidoo::setup::{HubFile, Mode, RestartHook, SetupCtx};
    use reqwest::StatusCode;

    use super::*;

    struct Rig {
        addr: SocketAddr,
        dir: tempfile::TempDir,
        _hub: Arc<Hub>,
        restarts: Arc<AtomicUsize>,
    }

    fn passwd(dir: &Path) -> String {
        std::fs::read_to_string(passwd_path(dir)).unwrap()
    }

    async fn rig(hub_user: &str, with_passwd: bool) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(BUNDLED_FILE),
            serde_json::to_vec(&bundled()).unwrap(),
        )
        .unwrap();
        if with_passwd {
            let p = passwd_path(dir.path());
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "nidoo:$7$old\nnidoo-app:$7$app\n").unwrap();
        }
        let file = HubFile {
            mqtt: Some(MqttConfig {
                user: Some(hub_user.to_owned()),
                password: Some("hub-secret-pw".to_owned()),
                ..MqttConfig::default()
            }),
            ..HubFile::default()
        };
        let restarts = Arc::new(AtomicUsize::new(0));
        let ctx = Arc::new(SetupCtx::new(
            dir.path().to_path_buf(),
            Mode::Run,
            file,
            None,
            Sections::default(),
            RestartHook::Record(Arc::clone(&restarts)),
        ));
        let (tx, _rx) = mpsc::channel(8);
        let hub = Hub::new(&Config::default(), tx);
        hub.set_setup(Arc::clone(&ctx));
        hub.set_broker_clients(Arc::new(BrokerClients::load(
            dir.path(),
            "nidoo",
            "nidoo",
            7,
        )));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, router(Arc::clone(&hub), ctx)).into_future());
        Rig {
            addr,
            dir,
            _hub: hub,
            restarts,
        }
    }

    async fn call(r: &Rig, method: reqwest::Method) -> (StatusCode, String, Value) {
        let resp = reqwest::Client::new()
            .request(
                method,
                format!("http://{}/api/v1/setup/broker/rotate", r.addr),
            )
            .send()
            .await
            .unwrap();
        let status = resp.status();
        let text = resp.text().await.unwrap();
        let json = serde_json::from_str(&text).unwrap_or(Value::Null);
        (status, text, json)
    }

    #[tokio::test]
    async fn post_without_the_bundled_login_is_refused() {
        for r in [rig("someone-else", true).await, rig("nidoo", false).await] {
            let (status, _, body) = call(&r, reqwest::Method::POST).await;
            assert_eq!(status, StatusCode::CONFLICT);
            assert_eq!(
                body["error"],
                "the hub does not use the bundled broker's login"
            );
            assert!(load(r.dir.path()).unwrap().pending_since.is_none());
        }
    }

    #[tokio::test]
    async fn post_without_a_tracker_is_refused() {
        let (tx, _rx) = mpsc::channel(8);
        let hub = Hub::new(&Config::default(), tx);
        let addr = serve(hub).await;
        let resp = reqwest::Client::new()
            .post(format!("http://{addr}/api/v1/setup/broker/rotate"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn post_changes_only_the_hubs_passwd_line() {
        let r = rig("nidoo", true).await;
        let (status, text, body) = call(&r, reqwest::Method::POST).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        assert_eq!(body["bundled"], true);
        assert!(body["rotation"]["since"].as_i64().unwrap() > 0);
        let pending = load(r.dir.path()).unwrap().pending_mqtt_password.unwrap();
        assert!(
            !text.contains(&pending) && !text.contains("hub-secret-pw"),
            "{text}"
        );
        let passwd = passwd(r.dir.path());
        assert!(passwd.contains("nidoo-app:$7$app\n"), "{passwd}");
        assert!(!passwd.contains("nidoo:$7$old"), "{passwd}");
        assert!(
            passwd.lines().any(|l| l.starts_with("nidoo:$7$")),
            "{passwd}"
        );
        assert!(load(r.dir.path()).unwrap().pending_since.is_some());
        let hub_json = std::fs::read(r.dir.path().join("hub.json"));
        assert!(hub_json.is_err(), "hub.json must not be written yet");
        assert_eq!(r.restarts.load(std::sync::atomic::Ordering::SeqCst), 0);

        let (status, _, body) = call(&r, reqwest::Method::POST).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            body["error"],
            "a password change is already waiting for the broker"
        );
    }

    #[tokio::test]
    async fn delete_puts_the_current_password_back() {
        let r = rig("nidoo", true).await;
        let (status, _, body) = call(&r, reqwest::Method::DELETE).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["error"], "no password change is waiting");

        call(&r, reqwest::Method::POST).await;
        let pending_line = passwd(r.dir.path());
        let (status, text, body) = call(&r, reqwest::Method::DELETE).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        assert!(body["rotation"].is_null());
        let b = load(r.dir.path()).unwrap();
        assert!(b.pending_mqtt_password.is_none() && b.pending_since.is_none());
        let now = passwd(r.dir.path());
        assert_ne!(now, pending_line);
        assert!(now.contains("nidoo-app:$7$app\n"));

        let (status, _, _) = call(&r, reqwest::Method::DELETE).await;
        assert_eq!(status, StatusCode::CONFLICT);
    }
}
