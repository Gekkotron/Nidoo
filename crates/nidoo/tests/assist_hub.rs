//! The assistant on a hub driven without a broker: plans executed, pending questions, the
//! turn log and the safety range from the home settings.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use nidoo::clock;
use nidoo::config::Config;
use nidoo::hub::{Hub, HubError};
use nidoo_api::{ConnectionStatus, HomeSettings};
use nidoo_assist::view::{
    AssistRequest, AssistTurn, OutcomeKind, PendingReply, QuestionKind, ShortcutTrace,
    TeachShortcut,
};
use nidoo_climate::doc::{OverrideOrigin, Setpoint, ZoneSettings, ZoneState};
use nidoo_core::command::Publish;
use nidoo_core::flow::Lang;
use nidoo_core::model::{Area, AreasDocument};
use tokio::sync::mpsc;

const LED_FIXTURE: &str = "light__0x60a423fffe94d1c6__light.json";
const LED_TOPIC: &str = "nidoo/light/0x60a423fffe94d1c6/light/config";
const LED_STATE_TOPIC: &str = "zigbee2mqtt/rooms/living/led_ceiling";
const LED_COMMAND_TOPIC: &str = "zigbee2mqtt/rooms/living/led_ceiling/set";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../nidoo-core/tests/fixtures/discovery/"
        ))
        .join(name),
    )
    .expect("fixture")
}

fn hub() -> (Arc<Hub>, mpsc::Receiver<Publish>) {
    let mut cfg = Config::default();
    cfg.topics.discovery_prefixes = vec!["nidoo".to_owned()];
    cfg.climate.enabled = true;
    cfg.commands.confirm_timeout_ms = 50;
    let (tx, rx) = mpsc::channel(256);
    let hub = Hub::new(&cfg, tx);
    hub.set_connection(ConnectionStatus::Online);
    (hub, rx)
}

/// Puts the entity whose id starts with `prefix` in `area`.
async fn place(hub: &Hub, prefix: &str, area: &str) -> String {
    let id = hub
        .snapshot()
        .entities
        .into_iter()
        .find(|e| e.id.starts_with(prefix))
        .unwrap_or_else(|| panic!("no entity {prefix}"))
        .id;
    let mut patch = serde_json::Map::new();
    patch.insert("area".to_owned(), serde_json::Value::from(area));
    hub.set_override(&id, &patch).await.expect("area override");
    id
}

/// The recorded Daikin `n`, placed in `area`.
async fn feed_daikin(hub: &Hub, n: u8, area: &str) -> String {
    let name = format!("climate__daikin_192_0_2_15{n}__climate.json");
    let topic = format!("nidoo/climate/daikin_192_0_2_15{n}/climate/config");
    hub.ingest(&topic, &fixture(&name));
    place(hub, &format!("daikin_192_0_2_15{n}"), area).await
}

fn set_led(hub: &Hub, on: bool) {
    let state: &[u8] = if on {
        br#"{"state":"ON","brightness":100}"#
    } else {
        br#"{"state":"OFF","brightness":100}"#
    };
    hub.ingest(LED_STATE_TOPIC, state);
}

/// A house: Salon (`living`, the LED and a Daikin) and Bureau (`office`, a Daikin), both
/// zones active.
async fn house() -> (Arc<Hub>, mpsc::Receiver<Publish>) {
    let (hub, rx) = hub();
    hub.set_areas(AreasDocument {
        areas: vec![
            Area {
                id: "living".into(),
                name: "Salon".into(),
                ..Area::default()
            },
            Area {
                id: "office".into(),
                name: "Bureau".into(),
                ..Area::default()
            },
        ],
    })
    .await
    .expect("areas");
    hub.ingest(LED_TOPIC, &fixture(LED_FIXTURE));
    place(&hub, "0x60a423fffe94d1c6", "living").await;
    set_led(&hub, false);
    feed_daikin(&hub, 0, "living").await;
    feed_daikin(&hub, 1, "office").await;
    for zone in ["living", "office"] {
        hub.set_climate_zone(
            zone,
            ZoneSettings {
                state: ZoneState::Active,
                ..ZoneSettings::default()
            },
        )
        .expect("zone");
    }
    (hub, rx)
}

/// Plays the broker: logs every publish topic and echoes the LED's new state.
fn echo(mut rx: mpsc::Receiver<Publish>, hub: Arc<Hub>) -> Arc<Mutex<Vec<String>>> {
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    tokio::spawn(async move {
        while let Some(publish) = rx.recv().await {
            sink.lock().unwrap().push(publish.topic.clone());
            if publish.topic == LED_COMMAND_TOPIC {
                let on = serde_json::from_str::<serde_json::Value>(&publish.payload)
                    .is_ok_and(|v| v["state"] == "ON");
                set_led(&hub, on);
            }
        }
    });
    log
}

fn drain(rx: &mut mpsc::Receiver<Publish>) -> Vec<Publish> {
    let mut out = Vec::new();
    while let Ok(p) = rx.try_recv() {
        out.push(p);
    }
    out
}

fn text(s: &str) -> AssistRequest {
    AssistRequest {
        client: "page-1".into(),
        text: Some(s.into()),
        reply: None,
        simulate: false,
        lang: None,
    }
}

fn reply(r: PendingReply) -> AssistRequest {
    AssistRequest {
        client: "page-1".into(),
        text: None,
        reply: Some(r),
        simulate: false,
        lang: None,
    }
}

fn simulated(s: &str) -> AssistRequest {
    AssistRequest {
        simulate: true,
        ..text(s)
    }
}

async fn say(hub: &Arc<Hub>, s: &str) -> AssistTurn {
    hub.assist(text(s)).await.expect("assist")
}

fn pending_id(turn: &AssistTurn) -> String {
    turn.question.as_ref().expect("a question").pending.clone()
}

fn overrides(hub: &Hub, zone: &str) -> Vec<nidoo_climate::doc::Override> {
    hub.climate_view()
        .unwrap()
        .zones
        .into_iter()
        .find(|z| z.zone == zone)
        .expect("zone")
        .overrides
}

#[tokio::test]
async fn lights_act_and_skip_already_on() {
    let (hub, rx) = house().await;
    let log = echo(rx, Arc::clone(&hub));
    let turn = say(&hub, "allume la lumière du salon").await;
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert!(turn.reply.contains("allumée"), "{}", turn.reply);
    assert!(log.lock().unwrap().iter().any(|t| t == LED_COMMAND_TOPIC));
    assert_eq!(turn.trace.actions.len(), 1);
    assert_eq!(turn.trace.actions[0].result, "ok");

    log.lock().unwrap().clear();
    let turn = say(&hub, "allume le salon").await;
    assert_eq!(turn.outcome, OutcomeKind::Acted);
    assert!(turn.reply.contains("déjà"), "{}", turn.reply);
    assert_eq!(turn.trace.actions[0].result, "skipped");
    assert!(!log.lock().unwrap().iter().any(|t| t == LED_COMMAND_TOPIC));
}

#[tokio::test]
async fn setpoint_override_shape() {
    let (hub, _rx) = house().await;
    let now = clock::now();
    let turn = hub
        .assist_at(text("mets le salon à 20"), now)
        .await
        .expect("assist");
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert!(
        turn.reply.contains("20 °C") && turn.reply.contains("Salon"),
        "{}",
        turn.reply
    );
    let held = overrides(&hub, "living");
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].entity, None);
    assert_eq!(held[0].setpoint, Some(Setpoint::Temp(20.0)));
    assert_eq!(held[0].mode, None);
    assert_eq!(held[0].origin, OverrideOrigin::User);
    assert_eq!(held[0].until, hub.hand_hold_until("living", now));
}

#[tokio::test]
async fn setpoint_replaces_hand_holds_on_the_units() {
    use nidoo_climate::doc::{Mode, Override};
    let (hub, _rx) = house().await;
    let now = clock::now();
    let until = hub.hand_hold_until("living", now);
    let unit = hub
        .snapshot()
        .entities
        .into_iter()
        .find(|e| e.id.starts_with("daikin_192_0_2_150"))
        .expect("living unit")
        .id;
    hub.set_climate_override(
        "living",
        Override {
            entity: Some(unit),
            setpoint: Some(Setpoint::Temp(19.0)),
            mode: Some(Mode::Heat),
            until,
            origin: OverrideOrigin::Hand,
        },
    )
    .await
    .expect("hand hold");
    assert_eq!(overrides(&hub, "living").len(), 1);
    let turn = hub
        .assist_at(text("mets le salon à 20"), now)
        .await
        .expect("assist");
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    let held = overrides(&hub, "living");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0].entity, None);
    assert_eq!(held[0].setpoint, Some(Setpoint::Temp(20.0)));
    assert_eq!(held[0].origin, OverrideOrigin::User);
}

#[tokio::test]
async fn simulate_publishes_nothing() {
    let (hub, mut rx) = house().await;
    drain(&mut rx);
    for sentence in [
        "allume la lumière du salon",
        "mets le salon à 21",
        "fais-moi un café",
        "il fait combien dans le bureau ?",
    ] {
        let turn = hub.assist(simulated(sentence)).await.expect("assist");
        assert!(turn.reply.starts_with("Simulation :"), "{}", turn.reply);
        assert!(turn.simulate);
    }
    assert!(drain(&mut rx).is_empty());
    assert!(overrides(&hub, "living").is_empty());
}

#[tokio::test]
async fn simulated_confirm_yes_publishes_nothing() {
    let (hub, mut rx) = house().await;
    drain(&mut rx);
    let turn = hub.assist(simulated("mets le salon à 25")).await.unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Confirming);
    let mut yes = reply(PendingReply::Yes {
        pending: pending_id(&turn),
    });
    yes.simulate = true;
    let turn = hub.assist(yes).await.unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Acted);
    assert!(turn.reply.starts_with("Simulation :"), "{}", turn.reply);
    assert!(drain(&mut rx).is_empty());
    assert!(overrides(&hub, "living").is_empty());
}

#[tokio::test]
async fn confirm_yes_then_acts() {
    let (hub, _rx) = house().await;
    let turn = say(&hub, "mets le salon à 25").await;
    assert_eq!(turn.outcome, OutcomeKind::Confirming);
    let question = turn.question.clone().unwrap();
    assert_eq!(question.kind, QuestionKind::Confirm);
    assert!(question.choices.is_empty());
    assert!(overrides(&hub, "living").is_empty());
    let turn = hub
        .assist(reply(PendingReply::Yes {
            pending: question.pending,
        }))
        .await
        .unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert_eq!(turn.text, "Oui");
    assert_eq!(
        overrides(&hub, "living")[0].setpoint,
        Some(Setpoint::Temp(25.0))
    );
}

#[tokio::test]
async fn confirm_no_does_nothing() {
    let (hub, _rx) = house().await;
    let turn = say(&hub, "mets le salon à 25").await;
    let turn = hub
        .assist(reply(PendingReply::No {
            pending: pending_id(&turn),
        }))
        .await
        .unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Answered);
    assert!(overrides(&hub, "living").is_empty());
}

#[tokio::test]
async fn typed_oui_answers_confirm() {
    let (hub, _rx) = house().await;
    say(&hub, "mets le salon à 25").await;
    let turn = say(&hub, "oui").await;
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert_eq!(
        overrides(&hub, "living")[0].setpoint,
        Some(Setpoint::Temp(25.0))
    );
}

fn english(s: &str) -> AssistRequest {
    AssistRequest {
        lang: Some(nidoo_core::flow::Lang::En),
        ..text(s)
    }
}

#[tokio::test]
async fn english_sentences_get_english_replies() {
    let (hub, rx) = house().await;
    let log = echo(rx, Arc::clone(&hub));
    let turn = hub
        .assist(english("turn on the lights in the salon"))
        .await
        .unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert!(log.lock().unwrap().iter().any(|t| t == LED_COMMAND_TOPIC));
    assert!(turn.reply.contains("Salon"), "{}", turn.reply);
    assert!(!turn.reply.contains("allum"), "{}", turn.reply);

    // A question asked in English is answered with a typed "yes".
    let turn = hub.assist(english("set the salon to 25")).await.unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Confirming, "{turn:?}");
    let turn = hub.assist(english("yes please")).await.unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert_eq!(
        overrides(&hub, "living")[0].setpoint,
        Some(Setpoint::Temp(25.0))
    );

    let turn = hub.assist(english("open the curtains")).await.unwrap();
    assert_eq!(turn.outcome, OutcomeKind::NotUnderstood);
    assert_eq!(turn.reply, "I didn't understand.");

    let turn = hub
        .assist(AssistRequest {
            simulate: true,
            ..english("turn off the salon")
        })
        .await
        .unwrap();
    assert!(turn.reply.starts_with("Simulation: "), "{}", turn.reply);
}

#[tokio::test]
async fn an_english_choice_is_tapped_and_said_in_english() {
    let (hub, _rx) = house().await;
    let turn = hub.assist(english("set the heating to 20")).await.unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Asked, "{turn:?}");
    assert!(turn.reply.contains(" or "), "{}", turn.reply);
    let turn = hub
        .assist(AssistRequest {
            lang: Some(nidoo_core::flow::Lang::En),
            ..reply(PendingReply::No {
                pending: pending_id(&turn),
            })
        })
        .await
        .unwrap();
    assert_eq!(turn.text, "No");
    assert_eq!(turn.reply, "OK, I won't do anything.");
}

#[tokio::test]
async fn choice_reply_acts() {
    let (hub, _rx) = house().await;
    let turn = say(&hub, "mets le chauffage à 20").await;
    assert_eq!(turn.outcome, OutcomeKind::Asked);
    let question = turn.question.clone().unwrap();
    assert_eq!(question.kind, QuestionKind::Choice);
    // In the house's room order.
    let order: Vec<String> = hub
        .snapshot()
        .areas
        .into_iter()
        .map(|a| a.name)
        .filter(|n| n == "Salon" || n == "Bureau")
        .collect();
    assert_eq!(question.choices, order);
    let bureau = order.iter().position(|n| n == "Bureau").unwrap();
    let turn = hub
        .assist(reply(PendingReply::Choice {
            pending: question.pending,
            choice: bureau,
        }))
        .await
        .unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert_eq!(turn.text, "Bureau");
    assert_eq!(overrides(&hub, "office").len(), 1);
    assert!(overrides(&hub, "living").is_empty());
}

#[tokio::test]
async fn typed_choice_answers_the_question() {
    let (hub, _rx) = house().await;
    say(&hub, "mets le chauffage à 20").await;
    let turn = say(&hub, "le bureau").await;
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert_eq!(overrides(&hub, "office").len(), 1);
}

#[tokio::test]
async fn pending_expires_after_60s() {
    let (hub, _rx) = house().await;
    let now = clock::now();
    let turn = hub
        .assist_at(text("mets le salon à 25"), now)
        .await
        .unwrap();
    let late = hub
        .assist_at(
            reply(PendingReply::Yes {
                pending: pending_id(&turn),
            }),
            now + 61,
        )
        .await;
    assert!(
        matches!(&late, Err(HubError::Rejected(m)) if m == "question expired"),
        "{late:?}"
    );
    let turn = hub.assist_at(text("oui"), now + 62).await.unwrap();
    assert_eq!(turn.outcome, OutcomeKind::NotUnderstood);
    assert!(overrides(&hub, "living").is_empty());
}

#[tokio::test]
async fn new_sentence_drops_pending() {
    let (hub, _rx) = house().await;
    let asked = say(&hub, "mets le salon à 25").await;
    let turn = say(&hub, "il fait combien dehors ?").await;
    assert_eq!(turn.outcome, OutcomeKind::Answered);
    let late = hub
        .assist(reply(PendingReply::Yes {
            pending: pending_id(&asked),
        }))
        .await;
    assert!(matches!(late, Err(HubError::Rejected(_))), "{late:?}");
    let turn = say(&hub, "oui").await;
    assert_eq!(turn.outcome, OutcomeKind::NotUnderstood);
    assert!(overrides(&hub, "living").is_empty());
}

#[tokio::test]
async fn pending_is_per_client() {
    let (hub, _rx) = house().await;
    say(&hub, "mets le salon à 25").await;
    let other = AssistRequest {
        client: "page-2".into(),
        ..text("oui")
    };
    let turn = hub.assist(other).await.unwrap();
    assert_eq!(turn.outcome, OutcomeKind::NotUnderstood);
    assert!(overrides(&hub, "living").is_empty());
}

#[tokio::test]
async fn empty_request_is_rejected() {
    let (hub, _rx) = house().await;
    let empty = AssistRequest {
        client: "page-1".into(),
        text: None,
        reply: None,
        simulate: false,
        lang: None,
    };
    assert!(matches!(
        hub.assist(empty).await,
        Err(HubError::Rejected(_))
    ));
    let blank = text("   ");
    assert!(matches!(
        hub.assist(blank).await,
        Err(HubError::Rejected(_))
    ));
}

#[tokio::test]
async fn turns_page_back_by_before() {
    fn ids(turns: &[AssistTurn]) -> Vec<&str> {
        turns.iter().map(|t| t.id.as_str()).collect()
    }
    let (hub, _rx) = house().await;
    let a = say(&hub, "fais-moi un café").await;
    let b = say(&hub, "il fait combien dehors ?").await;
    let c = say(&hub, "fais-moi un café").await;
    let first = hub.assist_turns(2, None).await;
    assert_eq!(ids(&first.turns), [c.id.as_str(), b.id.as_str()]);
    assert!(first.more);
    let next = hub.assist_turns(2, Some(&b.id)).await;
    assert_eq!(ids(&next.turns), [a.id.as_str()]);
    assert!(!next.more);
    let gone = hub.assist_turns(2, Some("nope")).await;
    assert!(gone.turns.is_empty() && !gone.more);
}

#[tokio::test]
async fn mark_wrong_flags_turn() {
    let (hub, _rx) = house().await;
    let turn = say(&hub, "il fait combien dans le bureau ?").await;
    hub.assist_mark_wrong(&turn.id).await.expect("mark");
    let turns = hub.assist_turns(10, None).await;
    assert!(!turns.kept);
    assert_eq!(turns.turns[0].id, turn.id);
    assert!(turns.turns[0].wrong);
    assert!(matches!(
        hub.assist_mark_wrong("nope").await,
        Err(HubError::UnknownTurn(_))
    ));
}

#[tokio::test]
async fn turns_are_newest_first() {
    let (hub, _rx) = house().await;
    let a = say(&hub, "fais-moi un café").await;
    let b = say(&hub, "il fait combien dehors ?").await;
    let turns = hub.assist_turns(10, None).await.turns;
    assert_eq!(
        turns.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        [b.id.as_str(), a.id.as_str()]
    );
    assert_eq!(hub.assist_turns(1, None).await.turns.len(), 1);
}

#[tokio::test]
async fn range_from_home_settings() {
    let (hub, _rx) = house().await;
    hub.set_home_settings(HomeSettings {
        assist_max_c: Some(25.0),
        ..HomeSettings::default()
    })
    .expect("settings");
    let turn = say(&hub, "mets le salon à 24").await;
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    let bad = HomeSettings {
        assist_min_c: Some(22.0),
        assist_max_c: Some(20.0),
        ..HomeSettings::default()
    };
    assert!(matches!(
        hub.set_home_settings(bad),
        Err(HubError::Rejected(_))
    ));
    let bad = HomeSettings {
        assist_max_c: Some(40.0),
        ..HomeSettings::default()
    };
    assert!(matches!(
        hub.set_home_settings(bad),
        Err(HubError::Rejected(_))
    ));
}

#[tokio::test]
async fn without_db_history_is_memory_only() {
    let (hub, _rx) = house().await;
    let first = say(&hub, "fais-moi un café").await;
    for _ in 0..100 {
        say(&hub, "il fait combien dehors ?").await;
    }
    let turns = hub.assist_turns(200, None).await;
    assert!(!turns.kept);
    assert_eq!(turns.turns.len(), 100);
    assert!(turns.turns.iter().all(|t| t.id != first.id));
}

#[tokio::test]
async fn a_simulated_question_stays_simulated() {
    let (hub, mut rx) = house().await;
    drain(&mut rx);
    let asked = hub.assist(simulated("mets le salon à 25")).await.unwrap();
    // The switch went off before the answer: the answer is still a simulation.
    let turn = hub
        .assist(reply(PendingReply::Yes {
            pending: pending_id(&asked),
        }))
        .await
        .unwrap();
    assert!(turn.simulate);
    assert!(turn.reply.starts_with("Simulation :"), "{}", turn.reply);
    hub.assist(simulated("mets le salon à 25")).await.unwrap();
    let typed = say(&hub, "oui").await;
    assert!(typed.simulate && typed.reply.starts_with("Simulation :"));
    assert!(drain(&mut rx).is_empty());
    assert!(overrides(&hub, "living").is_empty());
}

#[tokio::test]
async fn an_offline_light_is_reported_as_not_answering() {
    let (hub, _rx) = house().await;
    hub.ingest("zigbee2mqtt/bridge/state", br#"{"state":"offline"}"#);
    let turn = say(&hub, "allume la lumière du salon").await;
    assert_eq!(turn.outcome, OutcomeKind::Failed, "{turn:?}");
    assert!(turn.reply.contains("n'a pas répondu"), "{}", turn.reply);
    assert!(!turn.reply.contains("déjà"), "{}", turn.reply);
    assert_eq!(turn.trace.actions[0].result, "offline");
}

#[tokio::test]
async fn a_stale_tap_leaves_the_current_question_open() {
    let (hub, _rx) = house().await;
    let asked = say(&hub, "mets le salon à 25").await;
    let stale = hub
        .assist(reply(PendingReply::Yes {
            pending: "not-this-one".into(),
        }))
        .await
        .expect("a reply, not an error");
    assert_eq!(stale.outcome, OutcomeKind::Answered, "{stale:?}");
    assert!(stale.reply.contains("plus d'actualité"), "{}", stale.reply);
    assert!(overrides(&hub, "living").is_empty());
    // The real question still answers.
    let turn = hub
        .assist(reply(PendingReply::Yes {
            pending: pending_id(&asked),
        }))
        .await
        .unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert_eq!(
        overrides(&hub, "living")[0].setpoint,
        Some(Setpoint::Temp(25.0))
    );
}

#[tokio::test]
async fn typed_no_cancels_a_choice_question() {
    let (hub, _rx) = house().await;
    let asked = say(&hub, "mets le chauffage à 20").await;
    assert_eq!(asked.outcome, OutcomeKind::Asked);
    let turn = say(&hub, "non").await;
    assert_eq!(turn.outcome, OutcomeKind::Answered, "{turn:?}");
    assert!(turn.reply.starts_with("D'accord"), "{}", turn.reply);
    assert!(overrides(&hub, "living").is_empty());
    assert!(overrides(&hub, "office").is_empty());
    // A bare command after a choice question is a new sentence.
    say(&hub, "mets le chauffage à 20").await;
    let turn = say(&hub, "allume la lumière du salon").await;
    assert_ne!(turn.outcome, OutcomeKind::NotUnderstood, "{turn:?}");
}

#[tokio::test]
async fn an_overlong_client_id_is_rejected() {
    let (hub, _rx) = house().await;
    let long = AssistRequest {
        client: "x".repeat(nidoo::assist::MAX_CLIENT_LEN + 1),
        ..text("il fait combien dehors ?")
    };
    assert!(matches!(hub.assist(long).await, Err(HubError::Rejected(_))));
    let fine = AssistRequest {
        client: "x".repeat(nidoo::assist::MAX_CLIENT_LEN),
        ..text("il fait combien dehors ?")
    };
    assert!(hub.assist(fine).await.is_ok());
}

#[tokio::test]
async fn simulation_reports_like_a_real_run() {
    let (hub, mut rx) = house().await;
    drain(&mut rx);
    // The LED is off: switching it off is "already so", switching it on would act.
    let turn = hub
        .assist(simulated("éteins la lumière du salon"))
        .await
        .unwrap();
    assert!(turn.reply.contains("déjà"), "{}", turn.reply);
    assert_eq!(turn.trace.actions[0].result, "simulated skipped");
    let turn = hub
        .assist(simulated("allume la lumière du salon"))
        .await
        .unwrap();
    assert!(!turn.reply.contains("déjà"), "{}", turn.reply);
    assert_eq!(turn.trace.actions[0].result, "simulated ok");
    hub.ingest("zigbee2mqtt/bridge/state", br#"{"state":"offline"}"#);
    let turn = hub
        .assist(simulated("allume la lumière du salon"))
        .await
        .unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Failed, "{turn:?}");
    assert!(turn.reply.contains("n'a pas répondu"), "{}", turn.reply);
    assert_eq!(turn.trace.actions[0].result, "simulated offline");
    assert!(drain(&mut rx).is_empty());
}

#[tokio::test]
async fn a_refusal_is_told_in_french_and_kept_in_english_in_the_trace() {
    // Nobody echoes the command: the hub gives up with an English reason.
    let (hub, _rx) = house().await;
    let turn = say(&hub, "allume la lumière du salon").await;
    assert_eq!(turn.outcome, OutcomeKind::Failed, "{turn:?}");
    assert!(
        turn.reply.contains("pas de réponse de l'appareil"),
        "{}",
        turn.reply
    );
    assert!(!turn.reply.contains("no state change"), "{}", turn.reply);
    assert!(
        turn.trace.actions[0].result.contains("no state change"),
        "{}",
        turn.trace.actions[0].result
    );
}

const SHUTTER_FIXTURE: &str = "cover__0x847127fffe08106c__cover.json";
const SHUTTER_TOPIC: &str = "nidoo/cover/0x847127fffe08106c/cover/config";
const SHUTTER_STATE_TOPIC: &str = "zigbee2mqtt/rooms/living/shutter_south";
const SHUTTER_COMMAND_TOPIC: &str = "zigbee2mqtt/rooms/living/shutter_south/set";

fn set_shutter(hub: &Hub, position: u8) {
    let state = if position == 0 { "CLOSE" } else { "OPEN" };
    hub.ingest(
        SHUTTER_STATE_TOPIC,
        format!(r#"{{"position":{position},"state":"{state}"}}"#).as_bytes(),
    );
}

/// The house, plus the living room's shutter, fully open.
async fn shutter_house() -> (Arc<Hub>, mpsc::Receiver<Publish>) {
    let (hub, rx) = house().await;
    hub.ingest(SHUTTER_TOPIC, &fixture(SHUTTER_FIXTURE));
    let id = place(&hub, "0x847127fffe08106c", "living").await;
    mark_shutter(&hub, &id).await;
    set_shutter(&hub, 100);
    (hub, rx)
}

/// Gives an unclassed cover the `showAs: "shutter"` mark.
async fn mark_shutter(hub: &Hub, id: &str) {
    let mut patch = serde_json::Map::new();
    patch.insert("showAs".to_owned(), serde_json::Value::from("shutter"));
    hub.set_override(id, &patch).await.expect("shutter mark");
}

/// Plays the broker for the shutter: logs every publish and echoes the shutter's new position.
fn shutter_echo(
    mut rx: mpsc::Receiver<Publish>,
    hub: Arc<Hub>,
) -> Arc<Mutex<Vec<(String, String)>>> {
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    tokio::spawn(async move {
        while let Some(publish) = rx.recv().await {
            sink.lock()
                .unwrap()
                .push((publish.topic.clone(), publish.payload.clone()));
            if publish.topic == SHUTTER_COMMAND_TOPIC {
                let v = serde_json::from_str::<serde_json::Value>(&publish.payload)
                    .unwrap_or(serde_json::Value::Null);
                let position = match (v["state"].as_str(), v["position"].as_u64()) {
                    (_, Some(p)) => p as u8,
                    (Some("CLOSE"), _) => 0,
                    _ if publish.payload.contains("CLOSE") => 0,
                    _ => 100,
                };
                set_shutter(&hub, position);
            }
        }
    });
    log
}

fn shutter_payloads(log: &Mutex<Vec<(String, String)>>) -> Vec<String> {
    log.lock()
        .unwrap()
        .iter()
        .filter(|(t, _)| t == SHUTTER_COMMAND_TOPIC)
        .map(|(_, p)| p.clone())
        .collect()
}

#[tokio::test]
async fn shutters_close_and_skip_already_closed() {
    let (hub, rx) = shutter_house().await;
    let log = shutter_echo(rx, Arc::clone(&hub));
    let turn = say(&hub, "ferme les volets du salon").await;
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert!(turn.reply.contains("fermé"), "{}", turn.reply);
    assert_eq!(shutter_payloads(&log).len(), 1, "{:?}", log.lock().unwrap());
    assert_eq!(turn.trace.actions.len(), 1);
    assert_eq!(turn.trace.actions[0].result, "ok");

    log.lock().unwrap().clear();
    let turn = say(&hub, "ferme les volets du salon").await;
    assert_eq!(turn.outcome, OutcomeKind::Acted);
    assert!(turn.reply.contains("déjà"), "{}", turn.reply);
    assert_eq!(turn.trace.actions[0].result, "skipped");
    assert!(shutter_payloads(&log).is_empty());
}

/// Decided 2026-11-09: voice opens and closes shutters exactly like a typed sentence.
#[tokio::test]
async fn a_satellite_closes_the_shutters_like_a_typed_sentence() {
    let (hub, rx) = shutter_house().await;
    let log = shutter_echo(rx, Arc::clone(&hub));
    let turn = hub
        .assist(heard("0123456789ab", "ferme les volets du salon"))
        .await
        .expect("assist");
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert!(turn.reply.contains("fermé"), "{}", turn.reply);
    assert_eq!(shutter_payloads(&log).len(), 1, "{:?}", log.lock().unwrap());
    assert_eq!(turn.trace.gate, None);
}

#[tokio::test]
async fn shutter_position_publishes_the_position() {
    let (hub, rx) = shutter_house().await;
    let log = shutter_echo(rx, Arc::clone(&hub));
    let turn = say(&hub, "ouvre les volets du salon à 30 %").await;
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert!(turn.reply.contains("à 30 %"), "{}", turn.reply);
    let sent = shutter_payloads(&log);
    assert_eq!(sent.len(), 1);
    let v: serde_json::Value = serde_json::from_str(&sent[0]).expect("json payload");
    assert_eq!(v["position"], 30, "{}", sent[0]);
}

#[tokio::test]
async fn simulated_shutters_publish_nothing() {
    let (hub, mut rx) = shutter_house().await;
    drain(&mut rx);
    let turn = hub
        .assist(simulated("ferme tous les volets"))
        .await
        .expect("assist");
    assert!(turn.reply.starts_with("Simulation :"), "{}", turn.reply);
    assert!(drain(&mut rx).is_empty());
}

#[tokio::test]
async fn an_unmarked_unclassed_cover_is_not_a_shutter() {
    let (hub, rx) = shutter_house().await;
    let garage_hw = "0x847127fffe0810aa";
    let garage_text = String::from_utf8(fixture(SHUTTER_FIXTURE))
        .expect("utf8")
        .replace("0x847127fffe08106c", garage_hw)
        .replace("rooms/living/shutter_south", "rooms/living/garage_door");
    hub.ingest(
        &format!("nidoo/cover/{garage_hw}/cover/config"),
        garage_text.as_bytes(),
    );
    place(&hub, garage_hw, "living").await;
    hub.ingest(
        "zigbee2mqtt/rooms/living/garage_door",
        br#"{"position":0,"state":"CLOSE"}"#,
    );
    let log = shutter_echo(rx, Arc::clone(&hub));
    let turn = say(&hub, "ouvre les volets du salon").await;
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert_eq!(turn.trace.actions.len(), 1, "{turn:?}");
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .all(|(topic, _)| topic != "zigbee2mqtt/rooms/living/garage_door/set"),
        "{:?}",
        log.lock().unwrap()
    );
}

#[tokio::test]
async fn open_raises_a_half_open_shutter() {
    let (hub, rx) = shutter_house().await;
    set_shutter(&hub, 30);
    let log = shutter_echo(rx, Arc::clone(&hub));
    let turn = say(&hub, "ouvre les volets du salon").await;
    assert_eq!(turn.trace.actions[0].result, "ok", "{}", turn.reply);
    assert_eq!(shutter_payloads(&log).len(), 1);
}

const PLUG_FIXTURE: &str = "switch__0x00124b0024bc601e__switch.json";
const PLUG_TOPIC: &str = "nidoo/switch/0x00124b0024bc601e/switch/config";
const PLUG_STATE_TOPIC: &str = "zigbee2mqtt/rooms/garage/watering_stove";
const PLUG_COMMAND_TOPIC: &str = "zigbee2mqtt/rooms/garage/watering_stove/set";
const PLAIN_FIXTURE: &str = "switch__0x00124b0024beb326__switch.json";
const PLAIN_TOPIC: &str = "nidoo/switch/0x00124b0024beb326/switch/config";
const PLAIN_COMMAND_TOPIC: &str = "zigbee2mqtt/rooms/bedroom3/heater/set";

fn set_plug(hub: &Hub, on: bool) {
    let state = if on { "ON" } else { "OFF" };
    hub.ingest(
        PLUG_STATE_TOPIC,
        format!(r#"{{"state":"{state}"}}"#).as_bytes(),
    );
}

/// The house, plus a switch shown as a plug in the Bureau (on) and a plain switch there.
async fn plug_house(show_plug: bool) -> (Arc<Hub>, mpsc::Receiver<Publish>) {
    let (hub, rx) = house().await;
    hub.ingest(PLUG_TOPIC, &fixture(PLUG_FIXTURE));
    let plug = place(&hub, "0x00124b0024bc601e", "office").await;
    if show_plug {
        let mut patch = serde_json::Map::new();
        patch.insert("showAs".to_owned(), serde_json::Value::from("plug"));
        hub.set_override(&plug, &patch).await.expect("show as");
    }
    hub.ingest(PLAIN_TOPIC, &fixture(PLAIN_FIXTURE));
    place(&hub, "0x00124b0024beb326", "office").await;
    set_plug(&hub, true);
    (hub, rx)
}

/// Plays the broker: logs every publish topic and echoes the plug's new state.
fn plug_echo(mut rx: mpsc::Receiver<Publish>, hub: Arc<Hub>) -> Arc<Mutex<Vec<String>>> {
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    tokio::spawn(async move {
        while let Some(publish) = rx.recv().await {
            sink.lock().unwrap().push(publish.topic.clone());
            if publish.topic == PLUG_COMMAND_TOPIC {
                set_plug(
                    &hub,
                    publish.payload.contains("ON") && !publish.payload.contains("OFF"),
                );
            }
        }
    });
    log
}

fn sent_to(log: &Mutex<Vec<String>>, topic: &str) -> usize {
    log.lock().unwrap().iter().filter(|t| *t == topic).count()
}

#[tokio::test]
async fn a_plug_turns_off_and_skips_when_already_off() {
    let (hub, rx) = plug_house(true).await;
    let log = plug_echo(rx, Arc::clone(&hub));
    let turn = say(&hub, "éteins la prise du bureau").await;
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert_eq!(turn.trace.actions[0].result, "ok", "{}", turn.reply);
    assert!(turn.reply.contains("éteinte"), "{}", turn.reply);
    assert!(turn.reply.contains("Bureau"), "{}", turn.reply);
    assert_eq!(sent_to(&log, PLUG_COMMAND_TOPIC), 1);
    assert_eq!(sent_to(&log, PLAIN_COMMAND_TOPIC), 0);

    let turn = say(&hub, "éteins la prise du bureau").await;
    assert_eq!(turn.trace.actions[0].result, "skipped", "{}", turn.reply);
    assert!(turn.reply.contains("déjà"), "{}", turn.reply);
    assert_eq!(sent_to(&log, PLUG_COMMAND_TOPIC), 1);
}

#[tokio::test]
async fn simulated_plugs_publish_nothing() {
    let (hub, mut rx) = plug_house(true).await;
    drain(&mut rx);
    let turn = hub
        .assist(simulated("éteins toutes les prises"))
        .await
        .expect("assist");
    assert!(turn.reply.starts_with("Simulation :"), "{}", turn.reply);
    assert!(drain(&mut rx).is_empty());
}

#[tokio::test]
async fn a_switch_not_shown_as_a_plug_is_untouched() {
    let (hub, rx) = plug_house(false).await;
    let log = plug_echo(rx, Arc::clone(&hub));
    let turn = say(&hub, "éteins toutes les prises").await;
    assert_ne!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert_eq!(turn.reply, "Pas de prise dans la maison.");
    let turn = say(&hub, "éteins la prise du bureau").await;
    assert_eq!(turn.reply, "Pas de prise dans le Bureau.");
    assert_eq!(sent_to(&log, PLUG_COMMAND_TOPIC), 0);
    assert_eq!(sent_to(&log, PLAIN_COMMAND_TOPIC), 0);
}

/// A media player `node` (id `music_<node>`) on `music/<node>/…`, playing "Song 1", in `area`.
async fn feed_player(hub: &Hub, node: &str, area: &str) -> String {
    let config = serde_json::json!({
        "name": format!("Musique {node}"),
        "unique_id": format!("music_{node}"),
        "state_topic": format!("music/{node}/state"),
        "command_topic": format!("music/{node}/set"),
        "supported_features": ["play", "pause", "next", "previous", "play_media"],
        "device": {"identifiers": [format!("music_{node}")], "name": format!("Music {node}")}
    });
    hub.ingest(
        &format!("nidoo/media_player/music_{node}/player/config"),
        config.to_string().as_bytes(),
    );
    player_state(hub, node, "playing", "Song 1", 1);
    place(hub, &format!("music_{node}"), area).await
}

fn player_state(hub: &Hub, node: &str, state: &str, title: &str, minute: u8) {
    let payload = serde_json::json!({
        "state": state, "title": title, "artist": "Band", "duration_s": 200,
        "position_s": 0, "position_at": format!("2026-11-06T10:{minute:02}:00Z")
    });
    hub.ingest(
        &format!("music/{node}/state"),
        payload.to_string().as_bytes(),
    );
}

/// Plays the music server: logs every command payload and echoes what the command asked.
fn player_echo(mut rx: mpsc::Receiver<Publish>, hub: Arc<Hub>) -> Arc<Mutex<Vec<String>>> {
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    tokio::spawn(async move {
        while let Some(publish) = rx.recv().await {
            let Some(node) = publish
                .topic
                .strip_prefix("music/")
                .and_then(|t| t.strip_suffix("/set"))
            else {
                continue;
            };
            sink.lock()
                .unwrap()
                .push(format!("{node} {}", publish.payload));
            let cmd: serde_json::Value = serde_json::from_str(&publish.payload).unwrap();
            match cmd["command"].as_str().unwrap_or_default() {
                "pause" => player_state(&hub, node, "paused", "Song 1", 1),
                "play" => player_state(&hub, node, "playing", "Song 1", 2),
                "next" => player_state(&hub, node, "playing", "Song 2", 3),
                "play_media" => player_state(&hub, node, "playing", "Found", 4),
                _ => {}
            }
        }
    });
    log
}

/// A sound satellite `sid` whose Music volume is in `area`.
async fn feed_satellite(hub: &Hub, sid: &str, area: &str) {
    let config = serde_json::json!({
        "name": "Music volume",
        "unique_id": format!("nidoo_sound_{sid}_volume"),
        "state_topic": format!("nidoo-sound/{sid}/volume"),
        "command_topic": format!("nidoo-sound/{sid}/volume/set"),
        "min": 0, "max": 100, "device_class": "volume",
        "device": {"identifiers": [format!("nidoo_sound_{sid}")], "name": "Satellite"}
    });
    hub.ingest(
        &format!("nidoo/number/nidoo_sound_{sid}/volume/config"),
        config.to_string().as_bytes(),
    );
    hub.ingest(&format!("nidoo-sound/{sid}/volume"), b"40");
    // The Mute switch, as nidoo-sound publishes it: the hub folds it into the Music volume.
    let mute = serde_json::json!({
        "name": "Mute",
        "unique_id": format!("nidoo_sound_{sid}_mute"),
        "state_topic": format!("nidoo-sound/{sid}/mute"),
        "command_topic": format!("nidoo-sound/{sid}/mute/set"),
        "payload_on": "ON", "payload_off": "OFF", "device_class": "mute",
        "device": {"identifiers": [format!("nidoo_sound_{sid}")], "name": "Satellite"}
    });
    hub.ingest(
        &format!("nidoo/switch/nidoo_sound_{sid}/mute/config"),
        mute.to_string().as_bytes(),
    );
    hub.ingest(&format!("nidoo-sound/{sid}/mute"), b"OFF");
    place(hub, &format!("nidoo_sound_{sid}_volume"), area).await;
}

fn heard(sid: &str, s: &str) -> AssistRequest {
    AssistRequest {
        client: format!("satellite:{sid}"),
        ..text(s)
    }
}

#[tokio::test]
async fn joue_x_sends_play_media_and_replies_with_the_echoed_title() {
    let (hub, rx) = house().await;
    feed_player(&hub, "a", "living").await;
    let log = player_echo(rx, Arc::clone(&hub));
    let turn = say(&hub, "joue du Daft Punk").await;
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert_eq!(
        log.lock().unwrap().as_slice(),
        [r#"a {"command":"play_media","query":"du Daft Punk"}"#]
    );
    assert_eq!(turn.reply, "Je joue Found.");
}

#[tokio::test]
async fn next_replies_with_the_new_song() {
    let (hub, rx) = house().await;
    feed_player(&hub, "a", "living").await;
    let _log = player_echo(rx, Arc::clone(&hub));
    let turn = say(&hub, "chanson suivante").await;
    assert_eq!(turn.reply, "Song 2, Band.");
}

#[tokio::test]
async fn a_player_that_never_echoes_times_out() {
    let (hub, _rx) = house().await;
    feed_player(&hub, "a", "living").await;
    let turn = say(&hub, "chanson suivante").await;
    assert_eq!(turn.outcome, OutcomeKind::Failed, "{turn:?}");
    assert_eq!(turn.reply, "Le lecteur n'a pas répondu.");
}

#[tokio::test]
async fn satellite_turn_uses_its_room() {
    let (hub, rx) = house().await;
    feed_player(&hub, "a", "living").await;
    feed_player(&hub, "b", "office").await;
    feed_satellite(&hub, "0123456789ab", "office").await;
    let log = player_echo(rx, Arc::clone(&hub));
    let turn = hub
        .assist(heard("0123456789ab", "mets pause"))
        .await
        .expect("assist");
    assert_eq!(turn.reply, "Musique en pause.", "{turn:?}");
    assert_eq!(log.lock().unwrap().as_slice(), [r#"b {"command":"pause"}"#]);
    let turn = say(&hub, "mets pause").await;
    assert_eq!(turn.outcome, OutcomeKind::Asked, "{turn:?}");
    assert_eq!(
        turn.question.expect("a question").choices,
        // The hub names an entity "<device> <entity>", as Home Assistant does.
        vec!["Music a Musique a", "Music b Musique b"]
    );
}

#[tokio::test]
async fn simulated_media_turn_sends_nothing() {
    let (hub, mut rx) = house().await;
    feed_player(&hub, "a", "living").await;
    drain(&mut rx);
    let turn = hub
        .assist(simulated("chanson suivante"))
        .await
        .expect("assist");
    assert!(turn.reply.starts_with("Simulation :"), "{}", turn.reply);
    assert!(
        drain(&mut rx)
            .iter()
            .all(|p| !p.topic.starts_with("music/"))
    );
}

#[tokio::test]
async fn coupe_le_son_mutes_the_satellite_that_heard_it() {
    let (hub, mut rx) = house().await;
    feed_satellite(&hub, "0123456789ab", "office").await;
    drain(&mut rx);
    let echo = {
        let hub = Arc::clone(&hub);
        tokio::spawn(async move {
            let published = tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
                .await
                .expect("a publish within 2 s")
                .expect("a publish");
            hub.ingest(
                "nidoo-sound/0123456789ab/mute",
                published.payload.as_bytes(),
            );
            published
        })
    };
    let turn = hub
        .assist(heard("0123456789ab", "coupe le son"))
        .await
        .expect("assist");
    let published = echo.await.expect("echo");
    assert_eq!(published.topic, "nidoo-sound/0123456789ab/mute/set");
    assert_eq!(published.payload, "ON");
    assert_eq!(turn.reply, "Son coupé dans le Bureau.", "{turn:?}");
}

#[tokio::test]
async fn every_turn_tells_the_open_pages() {
    let (hub, rx) = house().await;
    let _log = echo(rx, Arc::clone(&hub));
    let mut events = hub.subscribe();
    let turn = hub
        .assist(AssistRequest {
            client: "satellite:0123456789ab".into(),
            ..text("allume la lumière du salon")
        })
        .await
        .expect("assist");
    let mut told = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let nidoo_api::WsEvent::AssistTurnAdded { id } = event {
            told.push(id);
        }
    }
    assert_eq!(told, [turn.id], "one event, naming the turn");
}

const VACUUM_FIXTURE: &str = "vacuum__roborock_40313ca8b964__roborock_40313ca8b964.json";
const VACUUM_TOPIC: &str = "nidoo/vacuum/roborock_40313ca8b964/roborock_40313ca8b964/config";
const KITCHEN_TOPIC: &str = "nidoo/button/roborock_40313ca8b964/clean_kitchen/config";
const KITCHEN_COMMAND_TOPIC: &str = "roborock/ha/clean_kitchen/press";

/// The vacuum's "Clean kitchen" button, a second entity of the vacuum's device.
const KITCHEN_BUTTON: &str = r#"{"name":"Clean kitchen","unique_id":"roborock_40313ca8b964_clean_kitchen","object_id":"roborock_40313ca8b964_clean_kitchen","device":{"identifiers":["roborock_40313ca8b964"],"name":"Roborock"},"command_topic":"roborock/ha/clean_kitchen/press","payload_press":"segment_clean [16]"}"#;

#[tokio::test]
async fn cleaning_the_kitchen_presses_the_vacuum_room_button() {
    let (hub, mut rx) = house().await;
    hub.ingest(VACUUM_TOPIC, &fixture(VACUUM_FIXTURE));
    hub.ingest(KITCHEN_TOPIC, KITCHEN_BUTTON.as_bytes());
    let turn = say(&hub, "nettoie la cuisine").await;
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert_eq!(turn.reply, "L'aspirateur nettoie la cuisine.", "{turn:?}");
    let sent = drain(&mut rx);
    let press = sent
        .iter()
        .find(|p| p.topic == KITCHEN_COMMAND_TOPIC)
        .unwrap_or_else(|| panic!("no press in {sent:?}"));
    assert_eq!(press.payload, "segment_clean [16]");
}

// Learned shortcuts.

const SHORTCUTS_TOPIC: &str = "nidoo/ui/_assist_shortcuts";

fn teach(phrase: &str, means: &str) -> TeachShortcut {
    TeachShortcut {
        lang: Lang::Fr,
        phrase: phrase.into(),
        means: means.into(),
    }
}

fn means_of(hub: &Hub) -> Vec<(String, String)> {
    hub.assist_shortcuts()
        .into_iter()
        .map(|s| (s.phrase, s.means))
        .collect()
}

#[tokio::test]
async fn a_taught_shortcut_runs_its_sentence() {
    let (hub, rx) = house().await;
    let log = echo(rx, Arc::clone(&hub));
    hub.teach_shortcut(teach("il fait sombre ici", "allume la lumière du salon"))
        .await
        .expect("teach");
    let turn = say(&hub, "Il fait sombre ici !").await;
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert!(log.lock().unwrap().iter().any(|t| t == LED_COMMAND_TOPIC));
    assert_eq!(turn.text, "Il fait sombre ici !");
    assert_eq!(
        turn.trace.shortcut,
        Some(ShortcutTrace {
            phrase: "il fait sombre ici".into(),
            means: "allume la lumière du salon".into(),
        })
    );
    assert_eq!(turn.trace.lang, Some(Lang::Fr));
    assert!(!turn.trace.tapped);
}

#[tokio::test]
async fn a_shortcut_only_matches_its_language() {
    let (hub, _rx) = house().await;
    hub.teach_shortcut(teach("il fait sombre ici", "allume la lumière du salon"))
        .await
        .expect("teach");
    // Nothing in "bonne nuit" reads as French: on an English screen it stays English.
    hub.teach_shortcut(teach("bonne nuit", "éteins la lumière du salon"))
        .await
        .expect("teach");
    let turn = hub.assist(english("bonne nuit")).await.unwrap();
    assert_eq!(turn.outcome, OutcomeKind::NotUnderstood, "{turn:?}");
    assert_eq!(turn.trace.shortcut, None);
    assert_eq!(turn.trace.lang, Some(Lang::En));
}

#[tokio::test]
async fn a_french_shortcut_typed_on_an_english_screen_still_runs() {
    let (hub, rx) = house().await;
    let log = echo(rx, Arc::clone(&hub));
    hub.teach_shortcut(teach("il fait sombre ici", "allume la lumière du salon"))
        .await
        .expect("teach");
    let turn = hub.assist(english("il fait sombre ici")).await.unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert!(log.lock().unwrap().iter().any(|t| t == LED_COMMAND_TOPIC));
    assert!(turn.trace.shortcut.is_some());
    assert_eq!(turn.trace.lang, Some(Lang::Fr));
}

#[tokio::test]
async fn an_english_question_on_a_french_screen_is_answered_in_english() {
    let (hub, _rx) = house().await;
    // No `lang`: the screen is French, the default.
    let turn = say(&hub, "What is the temperature of the salon?").await;
    assert_eq!(turn.outcome, OutcomeKind::Answered, "{turn:?}");
    assert_eq!(turn.trace.lang, Some(Lang::En));
    // The test house has no thermometer; the answer says so in English.
    assert_eq!(turn.reply, "No thermometer in the Salon.");

    let turn = say(&hub, "turn on the lights in the salon").await;
    assert_eq!(turn.trace.lang, Some(Lang::En));
    assert!(!turn.reply.contains("allum"), "{}", turn.reply);
}

#[tokio::test]
async fn a_french_question_on_an_english_screen_is_answered_in_french() {
    let (hub, _rx) = house().await;
    let turn = hub
        .assist(english("quelle est la température du salon ?"))
        .await
        .unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Answered, "{turn:?}");
    assert_eq!(turn.trace.lang, Some(Lang::Fr));
    assert!(turn.reply.contains("Salon"), "{}", turn.reply);
}

/// The house of [`house`] with the LED in "Salle de bain", plus an "Open space".
async fn mixed_names_house() -> (Arc<Hub>, mpsc::Receiver<Publish>) {
    let (hub, rx) = house().await;
    let area = |id: &str, name: &str| Area {
        id: id.into(),
        name: name.into(),
        ..Area::default()
    };
    hub.set_areas(AreasDocument {
        areas: vec![
            area("living", "Salon"),
            area("office", "Bureau"),
            area("bath", "Salle de bain"),
            area("open", "Open space"),
        ],
    })
    .await
    .expect("areas");
    place(&hub, "0x60a423fffe94d1c6", "bath").await;
    (hub, rx)
}

/// The words of a room name ("de", "open") may tell the other language: a sentence the
/// guessed language does not understand is still read in the screen's.
#[tokio::test]
async fn a_name_of_the_other_language_keeps_the_screen_language() {
    let (hub, rx) = mixed_names_house().await;
    let log = echo(rx, Arc::clone(&hub));
    let turn = hub.assist(english("salle de bain on")).await.unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert_eq!(turn.trace.lang, Some(Lang::En));
    assert!(log.lock().unwrap().iter().any(|t| t == LED_COMMAND_TOPIC));
    // No light is called "lampe" here: the English parser still finds the room, and asks.
    let turn = hub
        .assist(english("turn on lampe de la salle de bain"))
        .await
        .unwrap();
    assert_eq!(turn.outcome, OutcomeKind::Asked, "{turn:?}");
    assert_eq!(turn.trace.lang, Some(Lang::En));
    assert_eq!(turn.trace.room.as_deref(), Some("bath"));

    // French screen, English-named room: "open" is not the English verb here.
    let turn = say(&hub, "température open space").await;
    assert_eq!(turn.outcome, OutcomeKind::Answered, "{turn:?}");
    assert_eq!(turn.trace.lang, Some(Lang::Fr));
    assert_eq!(turn.reply, "Pas de thermomètre dans l'Open space.");
}

/// What neither language understands stays in the screen's language, whatever its words
/// read as: the Teach form sends the trace's language back with a sentence of the screen's.
#[tokio::test]
async fn a_sentence_no_language_understands_keeps_the_screen_language() {
    let (hub, _rx) = house().await;
    let turn = say(&hub, "what is the meaning of it all").await;
    assert_eq!(turn.outcome, OutcomeKind::NotUnderstood, "{turn:?}");
    assert_eq!(turn.trace.lang, Some(Lang::Fr));
    assert_eq!(turn.reply, "Je n'ai pas compris.");

    // "volume" reads as English, and no language understands the sentence.
    let turn = say(&hub, "volume à 50").await;
    assert_eq!(turn.outcome, OutcomeKind::NotUnderstood, "{turn:?}");
    assert_eq!(turn.trace.lang, Some(Lang::Fr));
    assert_eq!(turn.reply, "Je n'ai pas compris.");
    // Taught as the web does, with the turn's language and a French sentence.
    hub.teach_shortcut(TeachShortcut {
        lang: turn.trace.lang.expect("a language"),
        phrase: "volume à 50".into(),
        means: "allume la lumière du salon".into(),
    })
    .await
    .expect("teach");
    let turn = say(&hub, "volume à 50").await;
    assert!(turn.trace.shortcut.is_some(), "{turn:?}");
    assert_eq!(turn.trace.intent.as_deref(), Some("lights_on"));

    // The other way round, on an English screen.
    let turn = hub.assist(english("que sera sera")).await.unwrap();
    assert_eq!(turn.outcome, OutcomeKind::NotUnderstood, "{turn:?}");
    assert_eq!(turn.trace.lang, Some(Lang::En));
    assert_eq!(turn.reply, "I didn't understand.");
}

#[tokio::test]
async fn an_english_answer_to_a_french_question_is_understood() {
    let (hub, _rx) = house().await;
    let turn = say(&hub, "mets le salon à 25").await;
    assert_eq!(turn.outcome, OutcomeKind::Confirming, "{turn:?}");
    let turn = say(&hub, "yes please").await;
    assert_eq!(turn.outcome, OutcomeKind::Acted, "{turn:?}");
    assert_eq!(
        overrides(&hub, "living")[0].setpoint,
        Some(Setpoint::Temp(25.0))
    );
}

/// An answer is read in the language of its question, whatever the screen's: most answers
/// ("sure", "ouais") carry no word that tells their language.
#[tokio::test]
async fn an_answer_is_read_in_the_language_of_its_question() {
    let (hub, _rx) = house().await;
    // English questions on a French screen (a satellite is always one).
    for (answer, outcome) in [
        ("sure", OutcomeKind::Acted),
        ("yeah", OutcomeKind::Acted),
        ("go ahead", OutcomeKind::Acted),
        ("confirm", OutcomeKind::Acted),
        ("nope", OutcomeKind::Answered),
        ("cancel", OutcomeKind::Answered),
        ("never mind", OutcomeKind::Answered),
    ] {
        let turn = say(&hub, "set the heating in the salon to 25").await;
        assert_eq!(turn.outcome, OutcomeKind::Confirming, "{turn:?}");
        assert_eq!(turn.trace.lang, Some(Lang::En));
        let turn = say(&hub, answer).await;
        assert_eq!(turn.outcome, outcome, "{answer}: {turn:?}");
        assert!(turn.trace.tapped, "{answer}: {turn:?}");
        assert_eq!(turn.trace.lang, Some(Lang::En), "{answer}");
    }
    // French questions on an English screen.
    for (answer, outcome) in [
        ("ouais", OutcomeKind::Acted),
        ("vas-y", OutcomeKind::Acted),
        ("annule", OutcomeKind::Answered),
    ] {
        let turn = hub.assist(english("mets le salon à 25")).await.unwrap();
        assert_eq!(turn.outcome, OutcomeKind::Confirming, "{turn:?}");
        assert_eq!(turn.trace.lang, Some(Lang::Fr));
        let turn = hub.assist(english(answer)).await.unwrap();
        assert_eq!(turn.outcome, outcome, "{answer}: {turn:?}");
        assert!(turn.trace.tapped, "{answer}: {turn:?}");
        assert_eq!(turn.trace.lang, Some(Lang::Fr), "{answer}");
    }
}

#[tokio::test]
async fn pending_answer_beats_a_shortcut() {
    let (hub, _rx) = house().await;
    hub.teach_shortcut(teach("salon", "éteins la lumière du bureau"))
        .await
        .expect("teach");
    let asked = say(&hub, "mets le chauffage à 20").await;
    assert_eq!(asked.outcome, OutcomeKind::Asked, "{asked:?}");
    let answer = say(&hub, "salon").await;
    assert_eq!(answer.outcome, OutcomeKind::Acted, "{answer:?}");
    assert_eq!(answer.trace.shortcut, None);
    assert!(answer.trace.tapped, "{answer:?}");
    assert_eq!(overrides(&hub, "living").len(), 1);
}

#[tokio::test]
async fn a_shortcut_whose_sentence_asks_still_asks() {
    let (hub, mut rx) = house().await;
    hub.teach_shortcut(teach("il fait froid", "mets 25 degrés au salon"))
        .await
        .expect("teach");
    drain(&mut rx);
    let turn = say(&hub, "il fait froid").await;
    assert_eq!(turn.outcome, OutcomeKind::Confirming, "{turn:?}");
    assert!(turn.trace.shortcut.is_some());
    assert!(drain(&mut rx).is_empty());
}

#[tokio::test]
async fn shortcuts_never_chain() {
    let (hub, _rx) = house().await;
    hub.teach_shortcut(teach("bonne nuit", "éteins la lumière du salon"))
        .await
        .expect("teach");
    let err = hub
        .teach_shortcut(teach("dodo", "bonne nuit"))
        .await
        .expect_err("chained");
    assert!(matches!(err, HubError::Rejected(_)), "{err:?}");
}

#[tokio::test]
async fn teach_rejects_bad_input() {
    let (hub, _rx) = house().await;
    let ok = "allume la lumière du salon";
    for bad in [
        teach("", ok),
        teach("   ", ok),
        teach("?!", ok),
        teach("il fait sombre", "?!"),
        teach(&"a".repeat(201), ok),
        teach("il fait sombre", &"a".repeat(201)),
        teach("Allume la lumière du salon !", ok),
        teach("il fait sombre", "fais-moi un café"),
    ] {
        let err = hub.teach_shortcut(bad.clone()).await.expect_err("rejected");
        assert!(matches!(err, HubError::Rejected(_)), "{bad:?}: {err:?}");
    }
    let english_bad = TeachShortcut {
        lang: Lang::En,
        phrase: "dark".into(),
        means: "make me a coffee".into(),
    };
    let HubError::Rejected(msg) = hub.teach_shortcut(english_bad).await.unwrap_err() else {
        panic!("not rejected")
    };
    assert_eq!(
        msg,
        "\"make me a coffee\": I don't understand that sentence."
    );
    assert!(hub.assist_shortcuts().is_empty());
}

#[tokio::test]
async fn teaching_again_replaces_and_moves_first() {
    let (hub, _rx) = house().await;
    hub.teach_shortcut(teach("x", "allume la lumière du salon"))
        .await
        .unwrap();
    hub.teach_shortcut(teach("y", "éteins la lumière du salon"))
        .await
        .unwrap();
    hub.teach_shortcut(teach("X", "éteins la lumière du bureau"))
        .await
        .unwrap();
    assert_eq!(
        means_of(&hub),
        [
            ("X".to_owned(), "éteins la lumière du bureau".to_owned()),
            ("y".to_owned(), "éteins la lumière du salon".to_owned()),
        ]
    );
}

#[tokio::test]
async fn teach_caps_at_200() {
    let (hub, _rx) = house().await;
    for n in 0..200 {
        hub.teach_shortcut(teach(&format!("phrase {n}"), "allume la lumière du salon"))
            .await
            .unwrap_or_else(|e| panic!("{n}: {e}"));
    }
    let err = hub
        .teach_shortcut(teach("one too many", "allume la lumière du salon"))
        .await
        .expect_err("full");
    assert!(matches!(err, HubError::Rejected(_)), "{err:?}");
    hub.teach_shortcut(teach("phrase 7", "éteins la lumière du salon"))
        .await
        .expect("re-teaching still works");
    assert_eq!(hub.assist_shortcuts().len(), 200);
}

#[tokio::test]
async fn forget_removes_and_unknown_is_404() {
    let (hub, _rx) = house().await;
    let s = hub
        .teach_shortcut(teach("x", "allume la lumière du salon"))
        .await
        .unwrap();
    hub.forget_shortcut(&s.id).expect("forget");
    assert!(hub.assist_shortcuts().is_empty());
    assert!(matches!(
        hub.forget_shortcut(&s.id),
        Err(HubError::UnknownShortcut(_))
    ));
}

#[tokio::test]
async fn the_document_is_retained_and_reread() {
    let (hub, mut rx) = house().await;
    drain(&mut rx);
    hub.teach_shortcut(teach("il fait sombre ici", "allume la lumière du salon"))
        .await
        .unwrap();
    let published = drain(&mut rx)
        .into_iter()
        .find(|p| p.topic == SHORTCUTS_TOPIC)
        .expect("the document is published");
    assert!(published.retain);
    let doc: serde_json::Value = serde_json::from_str(&published.payload).unwrap();
    assert_eq!(doc["v"], 1);
    let (fresh, _rx) = self::hub();
    let mut events = fresh.subscribe();
    fresh.ingest(SHORTCUTS_TOPIC, published.payload.as_bytes());
    assert_eq!(means_of(&fresh), means_of(&hub));
    assert!(matches!(
        events.try_recv(),
        Ok(nidoo_api::WsEvent::AssistShortcutsChanged)
    ));
    // The hub's own publish comes back from the broker: nothing changed, nothing told.
    fresh.ingest(SHORTCUTS_TOPIC, published.payload.as_bytes());
    assert!(events.try_recv().is_err());
    // An empty payload clears the list.
    fresh.ingest(SHORTCUTS_TOPIC, b"");
    assert!(fresh.assist_shortcuts().is_empty());
}

#[tokio::test]
async fn an_undecodable_document_is_ignored() {
    let (hub, _rx) = house().await;
    hub.teach_shortcut(teach("x", "allume la lumière du salon"))
        .await
        .unwrap();
    let before = hub.assist_shortcuts();
    hub.ingest(SHORTCUTS_TOPIC, b"{not json");
    assert_eq!(hub.assist_shortcuts(), before);
    hub.ingest(SHORTCUTS_TOPIC, br#"{"v":2,"shortcuts":[]}"#);
    assert_eq!(hub.assist_shortcuts(), before);
}

#[tokio::test]
async fn a_satellite_keeps_its_room_through_a_shortcut() {
    let (hub, rx) = house().await;
    feed_player(&hub, "a", "living").await;
    feed_player(&hub, "b", "office").await;
    feed_satellite(&hub, "0123456789ab", "office").await;
    let log = player_echo(rx, Arc::clone(&hub));
    hub.teach_shortcut(teach("c'est trop fort", "mets pause"))
        .await
        .expect("teach");
    let turn = hub
        .assist(heard("0123456789ab", "c'est trop fort"))
        .await
        .expect("assist");
    assert_eq!(turn.reply, "Musique en pause.", "{turn:?}");
    assert_eq!(log.lock().unwrap().as_slice(), [r#"b {"command":"pause"}"#]);
}

#[tokio::test]
async fn a_stale_echo_does_not_revert_a_newer_list() {
    let (hub, mut rx) = house().await;
    drain(&mut rx);
    hub.teach_shortcut(teach("a", "allume la lumière du salon"))
        .await
        .unwrap();
    hub.teach_shortcut(teach("b", "éteins la lumière du salon"))
        .await
        .unwrap();
    let docs: Vec<Publish> = drain(&mut rx)
        .into_iter()
        .filter(|p| p.topic == SHORTCUTS_TOPIC)
        .collect();
    assert_eq!(docs.len(), 2);
    let both = means_of(&hub);
    assert_eq!(both.len(), 2);
    let mut events = hub.subscribe();
    hub.ingest(SHORTCUTS_TOPIC, docs[0].payload.as_bytes());
    assert_eq!(means_of(&hub), both);
    hub.ingest(SHORTCUTS_TOPIC, docs[1].payload.as_bytes());
    assert_eq!(means_of(&hub), both);
    assert!(events.try_recv().is_err(), "no change, nothing told");
}

/// A restore republishes the document from outside while the hub writes it too: the hub ends
/// on what the broker retains, the last document it delivered.
#[tokio::test]
async fn an_outside_document_between_own_publishes_ends_on_the_last() {
    let (hub, mut rx) = house().await;
    drain(&mut rx);
    hub.teach_shortcut(teach("a", "allume la lumière du salon"))
        .await
        .unwrap();
    hub.teach_shortcut(teach("b", "éteins la lumière du salon"))
        .await
        .unwrap();
    let docs: Vec<Publish> = drain(&mut rx)
        .into_iter()
        .filter(|p| p.topic == SHORTCUTS_TOPIC)
        .collect();
    assert_eq!(docs.len(), 2);
    let both = means_of(&hub);
    let other = serde_json::json!({"v": 1, "shortcuts": [{
        "id": "0000000000000001", "lang": "fr", "phrase": "z",
        "means": "éteins la lumière du salon", "at": 1
    }]});
    // The broker's order: own P1, the outside X, own P2 (retained).
    hub.ingest(SHORTCUTS_TOPIC, docs[0].payload.as_bytes());
    hub.ingest(SHORTCUTS_TOPIC, other.to_string().as_bytes());
    hub.ingest(SHORTCUTS_TOPIC, docs[1].payload.as_bytes());
    assert_eq!(means_of(&hub), both);
}

#[tokio::test]
async fn an_outside_document_still_applies() {
    let (hub, _rx) = house().await;
    hub.teach_shortcut(teach("a", "allume la lumière du salon"))
        .await
        .unwrap();
    let other = serde_json::json!({"v": 1, "shortcuts": [{
        "id": "0000000000000001", "lang": "fr", "phrase": "z",
        "means": "éteins la lumière du salon", "at": 1
    }]});
    let mut events = hub.subscribe();
    hub.ingest(SHORTCUTS_TOPIC, other.to_string().as_bytes());
    assert_eq!(
        means_of(&hub),
        [("z".to_owned(), "éteins la lumière du salon".to_owned())]
    );
    assert!(matches!(
        events.try_recv(),
        Ok(nidoo_api::WsEvent::AssistShortcutsChanged)
    ));
}
