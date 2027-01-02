//! The time, the date and timers, planned against the fictional house.

use nidoo_assist::fixture::{self, NOW};
use nidoo_assist::plan::plan_heard;
use nidoo_assist::{Action, ActionResult, Done, Plan, TimerView, plan, reply, sentence_lang};
use nidoo_core::flow::Lang;

fn answer_of(plan: &Plan) -> String {
    match plan {
        Plan::Answer { reply, .. } => reply.clone(),
        other => panic!("not an answer: {other:?}"),
    }
}

/// The reply the hub gives once the actions succeeded.
fn done_of(plan: &Plan, house: &nidoo_assist::House) -> String {
    match plan {
        Plan::Act { actions, done, .. } => {
            reply::done(done, &vec![ActionResult::Ok; actions.len()], house, false)
        }
        other => panic!("not an act: {other:?}"),
    }
}

#[test]
fn the_time_in_the_house_time_zone() {
    // NOW is 08:00 UTC on Friday 15 January 2027; the house is an hour ahead.
    let mut f = fixture::house();
    assert_eq!(
        answer_of(&plan("quelle heure est-il ?", &f.house())),
        "Il est 9 h 00."
    );
    f.now = NOW + 5 * 3600 + 7 * 60;
    assert_eq!(
        answer_of(&plan("Il est quelle heure ?", &f.house())),
        "Il est 14 h 07."
    );
    assert_eq!(
        answer_of(&plan("what time is it?", &f.house_en())),
        "It's 2:07 PM."
    );
    f.now = NOW - 9 * 3600 + 30 * 60;
    assert_eq!(
        answer_of(&plan("what's the time", &f.house_en())),
        "It's 12:30 AM."
    );
}

#[test]
fn the_date() {
    let f = fixture::house();
    assert_eq!(
        answer_of(&plan("quel jour sommes-nous ?", &f.house())),
        "Nous sommes le vendredi 15 janvier."
    );
    assert_eq!(
        answer_of(&plan("what's the date today?", &f.house_en())),
        "It's Friday, January 15."
    );
}

#[test]
fn a_timer_heard_by_a_satellite_rings_in_its_room() {
    let f = fixture::house();
    let p = plan_heard("mets un minuteur de 10 minutes", &f.house(), Some("bureau"));
    match &p {
        Plan::Act { actions, done, .. } => {
            assert_eq!(
                actions,
                &vec![Action::Timer {
                    area: "bureau".into(),
                    secs: 600
                }]
            );
            assert_eq!(
                done,
                &Done::Timer {
                    area: "bureau".into(),
                    secs: 600
                }
            );
        }
        other => panic!("not an act: {other:?}"),
    }
    assert_eq!(done_of(&p, &f.house()), "Minuteur de 10 minutes lancé.");
    let p = plan_heard(
        "set a timer for an hour and a half",
        &f.house_en(),
        Some("salon"),
    );
    assert_eq!(
        done_of(&p, &f.house_en()),
        "Timer set for 1 hour 30 minutes."
    );
}

#[test]
fn a_typed_timer_asks_which_room_has_speakers() {
    let f = fixture::house();
    match plan("mets un minuteur de 5 minutes", &f.house()) {
        Plan::Ask {
            question, choices, ..
        } => {
            assert_eq!(question, "Dans quelle pièce ?");
            let labels: Vec<&str> = choices.iter().map(|(l, _)| l.as_str()).collect();
            assert_eq!(labels, ["Salon", "Bureau"]);
        }
        other => panic!("not a question: {other:?}"),
    }
    match plan("mets un minuteur de 5 minutes dans le bureau", &f.house()) {
        Plan::Act { actions, .. } => assert_eq!(
            actions,
            vec![Action::Timer {
                area: "bureau".into(),
                secs: 300
            }]
        ),
        other => panic!("not an act: {other:?}"),
    }
}

#[test]
fn a_failed_timer_says_why() {
    let f = fixture::house();
    let p = plan_heard("minuteur 5 minutes", &f.house(), Some("salon"));
    let Plan::Act { done, .. } = &p else {
        panic!("not an act: {p:?}");
    };
    assert_eq!(
        reply::done(
            done,
            &[ActionResult::Failed("la voix n'est pas configurée".into())],
            &f.house(),
            false
        ),
        "Minuteur non lancé : la voix n'est pas configurée."
    );
}

fn with_timers() -> fixture::Fixture {
    let mut f = fixture::house();
    f.timers = vec![
        TimerView {
            id: "t1".into(),
            area: "salon".into(),
            secs: 300,
            ends_at: NOW + 252,
        },
        TimerView {
            id: "t2".into(),
            area: "bureau".into(),
            secs: 3600,
            ends_at: NOW + 3000,
        },
    ];
    f
}

#[test]
fn time_left() {
    let f = fixture::house();
    assert_eq!(
        answer_of(&plan("combien de temps reste-t-il ?", &f.house())),
        "Aucun minuteur en cours."
    );
    let mut f = with_timers();
    assert_eq!(
        answer_of(&plan("combien de temps reste-t-il ?", &f.house())),
        "2 minuteurs : il reste 4 minutes 12 secondes et 50 minutes."
    );
    f.timers.truncate(1);
    assert_eq!(
        answer_of(&plan("il reste combien sur le minuteur ?", &f.house())),
        "Il reste 4 minutes 12 secondes."
    );
    assert_eq!(
        answer_of(&plan("how much time is left?", &f.house_en())),
        "4 minutes 12 seconds left."
    );
}

#[test]
fn cancel_every_timer() {
    let f = with_timers();
    let p = plan("annule le minuteur", &f.house());
    match &p {
        Plan::Act { actions, .. } => assert_eq!(
            actions,
            &vec![
                Action::CancelTimer { id: "t1".into() },
                Action::CancelTimer { id: "t2".into() },
            ]
        ),
        other => panic!("not an act: {other:?}"),
    }
    assert_eq!(done_of(&p, &f.house()), "2 minuteurs annulés.");
    assert_eq!(
        answer_of(&plan("cancel the timer", &fixture::house().house_en())),
        "No timer running."
    );
}

#[test]
fn hints_and_range() {
    let f = fixture::house();
    assert_eq!(
        answer_of(&plan("mets un minuteur", &f.house())),
        "Pour un minuteur, dites par exemple « mets un minuteur de 10 minutes »."
    );
    assert_eq!(
        answer_of(&plan("minuteur de 30 heures", &f.house())),
        "Un minuteur va de 1 seconde à 24 heures."
    );
}

#[test]
fn the_ring_sentence() {
    assert_eq!(
        reply::timer_done(600, Lang::Fr),
        "Le minuteur de 10 minutes est terminé."
    );
    assert_eq!(
        reply::timer_done(90, Lang::En),
        "The timer for 1 minute 30 seconds is done."
    );
}

#[test]
fn the_language_is_told_by_the_words() {
    for s in [
        "what time is it?",
        "set a timer for 10 minutes",
        "how much time is left?",
        "cancel the timer",
        "what day is it?",
    ] {
        assert_eq!(sentence_lang(s, Lang::Fr), Lang::En, "{s}");
    }
    for s in [
        "quelle heure est-il ?",
        "mets un minuteur de 10 minutes",
        "combien de temps reste-t-il ?",
        "annule le minuteur",
        "quel jour sommes-nous ?",
    ] {
        assert_eq!(sentence_lang(s, Lang::En), Lang::Fr, "{s}");
    }
}
