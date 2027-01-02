use super::*;
use crate::fixture::{self, Fixture, entity, light, switch, unmarked_cover};
use crate::plan::{Done, plan_heard};
use nidoo_core::model::{Command, Kind};

fn close() -> Command {
    Command::Close
}

fn act(actions: Vec<Action>) -> Plan {
    Plan::Act {
        actions,
        done: Done::Mute {
            area: "garage".into(),
            on: true,
        },
        trace: Trace {
            intent: Some("test".into()),
            ..Trace::default()
        },
    }
}

fn switch_on(entity: &str) -> Action {
    Action::Switch {
        entity: entity.into(),
        command: Command::TurnOn {
            brightness: None,
            color: None,
            effect: None,
            color_temp: None,
        },
    }
}

fn cover_close(entity: &str) -> Action {
    Action::Cover {
        entity: entity.into(),
        command: close(),
    }
}

/// The fixture house, plus the entities a future security intent would touch.
fn secured() -> Fixture {
    let mut f = fixture::house();
    let mut garage = unmarked_cover("cover_garage", "Porte du garage", "garage", false);
    garage.device_class = Some("garage".into());
    let mut gate = unmarked_cover("cover_portail", "Portail", "garage", false);
    gate.device_class = Some("gate".into());
    let mut door = unmarked_cover("cover_porte", "Porte d'entrée", "salon", false);
    door.device_class = Some("door".into());
    let mut blind = unmarked_cover("cover_store", "Store", "salon", true);
    blind.device_class = Some("blind".into());
    let mut lock = entity("lock_entree", "Serrure", Kind::Generic, "salon");
    lock.component = "lock".into();
    f.entities.extend([
        garage,
        gate,
        door,
        blind,
        unmarked_cover("cover_inconnu", "Volet ?", "garage", false),
        entity("alarm_maison", "Alarme", Kind::AlarmPanel, "salon"),
        lock,
        switch("switch_porte", "Gâche", "salon", Some("door")),
    ]);
    f
}

#[test]
fn security_entities_are_sensitive() {
    let f = secured();
    let h = f.house();
    for (action, class) in [
        (switch_on("alarm_maison"), Sensitive::Alarm),
        (switch_on("switch_sirene"), Sensitive::Alarm),
        (switch_on("lock_entree"), Sensitive::Lock),
        (cover_close("cover_garage"), Sensitive::Garage),
        (cover_close("cover_portail"), Sensitive::Door),
        (cover_close("cover_porte"), Sensitive::Door),
        // No class and no shutter mark: it could be a garage door.
        (cover_close("cover_inconnu"), Sensitive::Door),
        (switch_on("switch_porte"), Sensitive::Door),
    ] {
        assert_eq!(sensitive(&action, &h), Some(class), "{action:?}");
    }
}

#[test]
fn shutters_and_everyday_things_are_not_sensitive() {
    let f = secured();
    let h = f.house();
    for action in [
        // A marked shutter, a blind, an open/close-only shutter: windows, never sensitive.
        cover_close("cover_baie"),
        cover_close("cover_store"),
        cover_close("cover_lea"),
        switch_on("switch_tv"),
        switch_on("switch_prise_bureau"),
        Action::Light {
            entity: "light_plafonnier".into(),
            command: close(),
        },
        Action::Setpoint {
            zone: "chambre_lea".into(),
            setpoint: 19.0,
        },
    ] {
        assert_eq!(sensitive(&action, &h), None, "{action:?}");
    }
    // An entity the house does not know: the command layer refuses it anyway.
    assert_eq!(sensitive(&switch_on("nope"), &h), None);
}

#[test]
fn voice_refuses_a_sensitive_act() {
    let f = secured();
    let plan = voice_gate(act(vec![cover_close("cover_garage")]), &f.house(), &[]);
    match plan {
        Plan::Answer { reply, trace } => {
            assert!(reply.contains("voix"), "{reply}");
            assert_eq!(trace.intent.as_deref(), Some("test"));
            let gate = trace.gate.expect("the gate says why");
            assert!(gate.contains("voix") && gate.contains("garage"), "{gate}");
        }
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn voice_refusal_is_in_english_for_an_english_house() {
    let f = secured();
    let plan = voice_gate(act(vec![switch_on("lock_entree")]), &f.house_en(), &[]);
    match plan {
        Plan::Answer { reply, .. } => assert!(reply.contains("voice"), "{reply}"),
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn one_sensitive_action_refuses_the_whole_plan() {
    let f = secured();
    let plan = act(vec![
        Action::Light {
            entity: "light_plafonnier".into(),
            command: close(),
        },
        switch_on("alarm_maison"),
    ]);
    assert!(matches!(
        voice_gate(plan, &f.house(), &[]),
        Plan::Answer { .. }
    ));
}

#[test]
fn an_intent_enabled_for_voice_passes() {
    let f = secured();
    let plan = act(vec![cover_close("cover_garage")]);
    assert_eq!(
        voice_gate(plan.clone(), &f.house(), &[Sensitive::Garage]),
        plan
    );
    // Enabling one class does not enable the others.
    let lock = act(vec![switch_on("lock_entree")]);
    assert!(matches!(
        voice_gate(lock, &f.house(), &[Sensitive::Garage]),
        Plan::Answer { .. }
    ));
}

#[test]
fn questions_and_answers_pass_untouched() {
    let f = secured();
    let h = f.house();
    for sentence in ["bonjour", "allume la lumière", "quelle température fait-il"] {
        let plan = plan_heard(sentence, &h, Some("salon"));
        assert!(!matches!(plan, Plan::Act { .. }), "{sentence}: {plan:?}");
        assert_eq!(voice_gate(plan.clone(), &h, &[]), plan, "{sentence}");
    }
}

/// Decided 2026-11-09: voice opens and closes shutters exactly like a typed sentence.
#[test]
fn voice_does_everything_the_assistant_does_today() {
    let f = fixture::house();
    let h = f.house();
    for sentence in [
        "ouvre les volets du salon",
        "ouvre tous les volets",
        "ferme tous les volets",
        "ouvre les volets du salon à 30 %",
        "ferme le volet de la chambre de léa",
        "allume la lumière du salon",
        "éteins la télé",
        "allume la prise du bureau",
        "mets la musique en pause",
        "monte le volume",
        "coupe le son",
        "lance l'aspirateur",
    ] {
        let plan = plan_heard(sentence, &h, Some("salon"));
        assert!(matches!(plan, Plan::Act { .. }), "{sentence}: {plan:?}");
        assert_eq!(voice_gate(plan.clone(), &h, &[]), plan, "{sentence}");
    }
}

#[test]
fn a_light_is_never_sensitive_even_in_the_garage() {
    let mut f = fixture::house();
    f.entities
        .push(light("light_garage", "Garage", "garage", false));
    let plan = plan_heard("allume la lumière du garage", &f.house(), None);
    assert!(matches!(plan, Plan::Act { .. }), "{plan:?}");
    assert_eq!(voice_gate(plan.clone(), &f.house(), &[]), plan);
}
