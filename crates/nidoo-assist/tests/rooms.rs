//! Room words: an outdoor area, English room nouns for French-named areas, a light's name said
//! before the room, and the whole house.

use nidoo_assist::fixture;
use nidoo_assist::{Action, ActionResult, Plan, plan, reply};
use nidoo_core::model::Command;

/// The entities the plan acts on, with whether each is switched on (`TurnOn` / open).
fn acted(plan: &Plan) -> Vec<(String, bool)> {
    match plan {
        Plan::Act { actions, .. } => actions
            .iter()
            .map(|a| match a {
                Action::Light { entity, command }
                | Action::Cover { entity, command }
                | Action::Switch { entity, command } => (
                    entity.clone(),
                    matches!(command, Command::TurnOn { .. } | Command::Open),
                ),
                other => panic!("unexpected action: {other:?}"),
            })
            .collect(),
        other => panic!("not an act: {other:?}"),
    }
}

fn fr(s: &str) -> Plan {
    plan(s, &fixture::english_ids().house())
}

fn en(s: &str) -> Plan {
    plan(s, &fixture::english_ids().house_en())
}

fn off(id: &str) -> Vec<(String, bool)> {
    vec![(id.to_string(), false)]
}

fn on(id: &str) -> Vec<(String, bool)> {
    vec![(id.to_string(), true)]
}

#[test]
fn dehors_names_the_outdoor_area() {
    assert_eq!(acted(&fr("éteins la lumière dehors")), off("light_dehors"));
    assert_eq!(
        acted(&fr("Éteint la lumière de dehors.")),
        off("light_dehors")
    );
    assert_eq!(
        acted(&fr("éteins la lumière à l'extérieur")),
        off("light_dehors")
    );
    assert_eq!(acted(&fr("ferme le volet dehors")), off("cover_dehors"));
}

#[test]
fn outside_names_the_outdoor_area_in_english() {
    assert_eq!(
        acted(&en("Turn off the light outside.")),
        off("light_dehors")
    );
    assert_eq!(
        acted(&en("turn off the outside light")),
        off("light_dehors")
    );
}

#[test]
fn dehors_still_reads_the_outdoor_temperature() {
    let f = fixture::house();
    match plan("il fait combien dehors ?", &f.house()) {
        Plan::Answer { reply, .. } => assert_eq!(reply, "Il fait 7 °C dehors."),
        other => panic!("not an answer: {other:?}"),
    }
}

#[test]
fn a_house_without_an_outdoor_area_says_so() {
    let f = fixture::house();
    match plan("allume la lumière dehors", &f.house()) {
        Plan::Answer { reply, .. } => assert_eq!(reply, "Je ne connais pas de pièce « dehors »."),
        other => panic!("not an answer: {other:?}"),
    }
}

#[test]
fn english_room_nouns_reach_french_named_areas() {
    assert_eq!(acted(&en("turn on the bathroom light")), on("light_bain"));
    assert_eq!(
        acted(&en("turn on the light in the bathroom")),
        on("light_bain")
    );
    assert_eq!(acted(&en("turn on the stairs light")), on("light_escalier"));
    assert_eq!(acted(&en("turn on the light upstairs")), on("light_etage"));
    assert_eq!(
        acted(&en("turn on the living room lights")),
        vec![
            ("light_canape".to_string(), true),
            ("light_table".to_string(), true),
            ("light_tele".to_string(), true),
        ]
    );
}

#[test]
fn french_room_nouns_reach_english_named_areas() {
    let mut f = fixture::english_ids();
    for a in &mut f.areas {
        a.name = a.id.clone();
    }
    let p = |s: &str| plan(s, &f.house());
    assert_eq!(
        acted(&p("allume la lumière de la salle de bain")),
        on("light_bain")
    );
    assert_eq!(acted(&p("allume l'escalier")), on("light_escalier"));
    assert_eq!(acted(&p("allume la lumière à l'étage")), on("light_etage"));
}

#[test]
fn a_light_named_before_the_room() {
    assert_eq!(
        acted(&fr("Allume la lumière du canapé au salon.")),
        on("light_canape")
    );
    assert_eq!(
        acted(&fr("Allume la lumière table salon.")),
        on("light_table")
    );
    assert_eq!(
        acted(&fr("Allume la lumière télé salon.")),
        on("light_tele")
    );
    assert_eq!(
        acted(&fr("allume la lumière canapé au salon")),
        on("light_canape")
    );
}

#[test]
fn an_unknown_name_before_a_room_asks_which_light() {
    match fr("allume la lumière du frigo au salon") {
        Plan::Ask { question, .. } => assert_eq!(question, "Quelle lumière du Salon ?"),
        other => panic!("not a question: {other:?}"),
    }
}

#[test]
fn every_light_of_the_house() {
    let f = fixture::english_ids();
    let every: Vec<(String, bool)> = f
        .entities
        .iter()
        .filter(|e| e.id.starts_with("light_"))
        .map(|e| (e.id.clone(), false))
        .collect();
    assert_eq!(acted(&fr("éteins toutes les lumières")), every);
    assert_eq!(
        acted(&fr("Éteint toutes les lumières de la maison.")),
        every
    );
    assert_eq!(acted(&fr("éteins les lumières partout")), every);
    assert_eq!(acted(&fr("éteins tout")), every);
    assert_eq!(acted(&en("turn off all the lights")), every);
    assert_eq!(acted(&en("turn everything off")), every);
}

#[test]
fn every_light_reply_names_the_house() {
    let f = fixture::english_ids();
    let results = |p: &Plan| match p {
        Plan::Act { actions, .. } => vec![ActionResult::Ok; actions.len()],
        other => panic!("not an act: {other:?}"),
    };
    let told = |p: Plan, house: &nidoo_assist::House| match &p {
        Plan::Act { done, .. } => reply::done(done, &results(&p), house, false),
        other => panic!("not an act: {other:?}"),
    };
    assert_eq!(
        told(fr("éteins toutes les lumières"), &f.house()),
        "Toutes les lumières éteintes (8 lumières)."
    );
    let mut colours = fixture::english_ids();
    colours.entities = colours
        .entities
        .into_iter()
        .map(|e| {
            if e.id.starts_with("light_") {
                fixture::coloured(e)
            } else {
                e
            }
        })
        .collect();
    assert_eq!(
        told(
            plan("allume toutes les lumières en rouge", &colours.house()),
            &colours.house()
        ),
        "Toutes les lumières allumées en rouge (8 lumières)."
    );
    assert_eq!(
        told(en("turn off all the lights"), &f.house_en()),
        "All lights off (8 lights)."
    );
}

#[test]
fn a_bare_light_order_still_asks_the_room() {
    match fr("allume la lumière") {
        Plan::Ask { question, .. } => assert_eq!(question, "Dans quelle pièce ?"),
        other => panic!("not a question: {other:?}"),
    }
}

#[test]
fn a_shutter_named_before_the_room() {
    assert_eq!(
        acted(&fr("ferme le volet pergola dehors")),
        off("cover_dehors")
    );
}
