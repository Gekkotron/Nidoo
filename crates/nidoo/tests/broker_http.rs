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
