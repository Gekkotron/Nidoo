//! The sentences the assistant must keep getting right, on the fictional house.

use nidoo_assist::fixture;
use nidoo_assist::{Action, Plan, plan};
use nidoo_core::model::{Command, Hs};

enum Expect {
    Lights(bool, &'static [&'static str]),
    /// Every light listed, in order, sent the same command (a colour, a brightness).
    LightsCmd(Command, &'static [&'static str]),
    Setpoint(&'static str, f64),
    Confirm(&'static str, f64),
    Answer(&'static str),
    Ask(&'static [&'static str]),
    /// Every shutter listed, in order, sent the same command.
    Covers(Command, &'static [&'static str]),
    /// Every TV or plug listed, in order, sent the same command.
    Switches(Command, &'static [&'static str]),
    /// One media command to the player: the action ("play_media" for a search) and the query.
    Media(&'static str, &'static str, Option<&'static str>),
    /// Each speaker control listed, in order, with its command.
    Speaker(&'static [(&'static str, Command)]),
    /// One vacuum command per entity listed: "press" for a room button, else the `VacuumAction`'s
    /// action.
    Vacuum(&'static str, &'static [&'static str]),
    NotUnderstood,
}

use Expect::*;

const ROWS: &[(&str, Expect)] = &[
    (
        "allume la lumière du salon",
        Lights(
            true,
            &[
                "light_plafonnier",
                "light_lampe_table",
                "light_led",
                "light_ambiance_tv",
            ],
        ),
    ),
    (
        "éteins le salon",
        Lights(
            false,
            &[
                "light_plafonnier",
                "light_lampe_table",
                "light_led",
                "light_ambiance_tv",
            ],
        ),
    ),
    (
        "éteins tout dans le salon",
        Lights(
            false,
            &[
                "light_plafonnier",
                "light_lampe_table",
                "light_led",
                "light_ambiance_tv",
            ],
        ),
    ),
    ("éteins la led du salon", Lights(false, &["light_led"])),
    (
        "allume le plafonnier en bleu",
        Answer("« Plafonnier » ne prend pas de couleur."),
    ),
    (
        "allume les leds du salon en bleu à 100 %",
        LightsCmd(
            Command::TurnOn {
                brightness: Some(255),
                color: Some(Hs { h: 225.0, s: 100.0 }),
                effect: None,
                color_temp: None,
            },
            &["light_led"],
        ),
    ),
    (
        "allume la led à 50 %",
        LightsCmd(
            Command::TurnOn {
                brightness: Some(128),
                color: None,
                effect: None,
                color_temp: None,
            },
            &["light_led"],
        ),
    ),
    (
        "allume la led du salon à 50 % en rouge",
        LightsCmd(
            Command::TurnOn {
                brightness: Some(128),
                color: Some(Hs { h: 0.0, s: 100.0 }),
                effect: None,
                color_temp: None,
            },
            &["light_led"],
        ),
    ),
    (
        "allume le plafonnier à 50 %",
        Answer("« Plafonnier » n'a pas de luminosité réglable."),
    ),
    (
        "allume la led à 150 %",
        Answer("La luminosité va de 1 à 100 %."),
    ),
    ("éteins le salon à 50 %", NotUnderstood),
    ("mets le salon à 20 %", NotUnderstood),
    ("allume la prise du bureau à 50 %", NotUnderstood),
    ("éteins le salon en rouge", NotUnderstood),
    ("mets le chauffage du salon en rouge", NotUnderstood),
    (
        "allumme la lampe de la chambre de Léa",
        Lights(true, &["light_lampe_lea"]),
    ),
    (
        "etein la lumière chez Léa",
        Lights(false, &["light_lampe_lea"]),
    ),
    ("allume la chambre", Ask(&["Chambre Léa", "Chambre Tom"])),
    (
        "quelle température fait-il dans le salon ?",
        Answer("Il fait 18,2 °C dans le Salon."),
    ),
    (
        "il fait combien dans le bureau ?",
        Answer("Il fait 20,1 °C dans le Bureau."),
    ),
    ("il fait combien dehors ?", Answer("Il fait 7 °C dehors.")),
    ("mets le salon à 20 degrés", Setpoint("salon", 20.0)),
    (
        "règle le chauffage du salon à 19,5",
        Setpoint("salon", 19.5),
    ),
    (
        "baisse un peu le chauffage du salon",
        Setpoint("salon", 17.5),
    ),
    (
        "monte le chauffage d'un degré chez Léa",
        Setpoint("chambre_lea", 17.5),
    ),
    (
        "mets la chambre de Léa à dix-huit",
        Setpoint("chambre_lea", 18.0),
    ),
    ("mets le salon à 25", Confirm("salon", 25.0)),
    (
        "mets le salon à 40",
        Answer("Le chauffage du Salon accepte de 10 à 30 °C : 40 °C est hors limites."),
    ),
    (
        "mets le bureau à 19",
        Answer("Pas de chauffage piloté dans le Bureau."),
    ),
    (
        "allume le chauffage du salon",
        Answer("Dis-moi une température, par exemple « mets le salon à 19 »."),
    ),
    (
        "allume les 3 lumières du salon",
        Lights(
            true,
            &[
                "light_plafonnier",
                "light_lampe_table",
                "light_led",
                "light_ambiance_tv",
            ],
        ),
    ),
    ("mets le salon à 20 %", NotUnderstood),
    ("fais-moi un café", NotUnderstood),
    ("allume et éteins le salon", NotUnderstood),
    ("n'éteins pas le salon", NotUnderstood),
    (
        "ferme les volets du salon",
        Covers(Command::Close, &["cover_baie", "cover_fenetre"]),
    ),
    (
        "ferme tous les volets",
        Covers(
            Command::Close,
            &["cover_baie", "cover_fenetre", "cover_lea"],
        ),
    ),
    (
        "ouvre les volets du salon à 30 %",
        Covers(
            Command::SetPosition { position: 30 },
            &["cover_baie", "cover_fenetre"],
        ),
    ),
    ("ferme les volets", Ask(&["Salon", "Chambre Léa"])),
    ("ne ferme pas les volets", NotUnderstood),
    ("ferme les rideaux du salon", NotUnderstood),
    ("monte le salon", NotUnderstood),
    (
        "allume la télé",
        Switches(
            Command::TurnOn {
                brightness: None,
                color: None,
                effect: None,
                color_temp: None,
            },
            &["switch_tv"],
        ),
    ),
    (
        "éteins la télé du salon",
        Switches(Command::TurnOff, &["switch_tv"]),
    ),
    (
        "éteins les télés",
        Switches(Command::TurnOff, &["switch_tv"]),
    ),
    (
        "éteins la prise du bureau",
        Switches(Command::TurnOff, &["switch_prise_bureau"]),
    ),
    (
        "éteins toutes les prises",
        Switches(
            Command::TurnOff,
            &["switch_prise_bureau", "switch_prise_tom"],
        ),
    ),
    ("éteins les prises", Ask(&["Bureau", "Chambre Tom"])),
    (
        "éteins la prise du garage",
        Answer("Pas de prise dans le Garage."),
    ),
    (
        "éteins la prise cafetière",
        Switches(Command::TurnOff, &["switch_prise_bureau"]),
    ),
    ("éteins la prise de la sirène", NotUnderstood),
    ("allume la télé et la prise", NotUnderstood),
    ("allume la prise du bureau à 50 %", NotUnderstood),
    ("la télé est allumée", NotUnderstood),
    (
        "allume la lumière du salon tv",
        Answer("Pas de lumière dans le Salon TV."),
    ),
    ("mets pause", Media("player_music", "pause", None)),
    ("chanson suivante", Media("player_music", "next", None)),
    (
        "joue du Daft Punk",
        Media("player_music", "play_media", Some("du Daft Punk")),
    ),
    ("mets de la musique", Media("player_music", "play", None)),
    (
        "c'est quoi cette chanson ?",
        Answer("Get Lucky, de Daft Punk."),
    ),
    (
        "monte le son du salon",
        Speaker(&[("number_salon_volume", Command::SetNumber { value: 50.0 })]),
    ),
    (
        "baisse un peu le son du salon",
        Speaker(&[("number_salon_volume", Command::SetNumber { value: 35.0 })]),
    ),
    (
        "coupe le son du salon",
        Speaker(&[(
            "switch_salon_mute",
            Command::TurnOn {
                brightness: None,
                color: None,
                effect: None,
                color_temp: None,
            },
        )]),
    ),
    ("monte le son", Ask(&["Salon", "Bureau"])),
    (
        "aspire la cuisine",
        Vacuum("press", &["vacuum_robot_clean_kitchen"]),
    ),
    (
        "lance l'aspirateur dans la cuisine",
        Vacuum("press", &["vacuum_robot_clean_kitchen"]),
    ),
    (
        "nettoie la cuisine",
        Vacuum("press", &["vacuum_robot_clean_kitchen"]),
    ),
    (
        "nettoie le salon",
        Vacuum("press", &["vacuum_robot_clean_living_room"]),
    ),
    (
        "passe l'aspirateur dans le bureau",
        Vacuum("press", &["vacuum_robot_clean_office"]),
    ),
    (
        "aspire la salle de bain",
        Vacuum("press", &["vacuum_robot_clean_bathroom"]),
    ),
    (
        "nettoie l'entrée",
        Vacuum("press", &["vacuum_robot_clean_entrance"]),
    ),
    ("lance l'aspirateur", Vacuum("start", &["vacuum_robot"])),
    ("passe l'aspirateur", Vacuum("start", &["vacuum_robot"])),
    ("aspire", Vacuum("start", &["vacuum_robot"])),
    ("nettoie la maison", Vacuum("start", &["vacuum_robot"])),
    ("aspire partout", Vacuum("start", &["vacuum_robot"])),
    ("arrête l'aspirateur", Vacuum("stop", &["vacuum_robot"])),
    ("stop l'aspirateur", Vacuum("stop", &["vacuum_robot"])),
    (
        "mets l'aspirateur en pause",
        Vacuum("pause", &["vacuum_robot"]),
    ),
    ("pause l'aspirateur", Vacuum("pause", &["vacuum_robot"])),
    (
        "renvoie l'aspirateur à la base",
        Vacuum("return_to_base", &["vacuum_robot"]),
    ),
    (
        "ramène l'aspirateur à sa base",
        Vacuum("return_to_base", &["vacuum_robot"]),
    ),
    (
        "l'aspirateur rentre à la base",
        Vacuum("return_to_base", &["vacuum_robot"]),
    ),
    ("n'aspire pas la cuisine", NotUnderstood),
    (
        "nettoie le garage",
        Answer(
            "L'aspirateur ne connaît pas la pièce « garage ». Pièces : kitchen, living room, bathroom, entrance, office.",
        ),
    ),
];

#[test]
fn regression_table() {
    let f = fixture::house();
    let house = f.house();
    let mut failures = Vec::new();
    for (sentence, expect) in ROWS {
        let got = plan(sentence, &house);
        let ok = match (expect, &got) {
            (Lights(on, ids), Plan::Act { actions, .. }) => {
                fn command(a: &Action) -> Option<(&str, Command)> {
                    match a {
                        Action::Light { entity, command } => Some((entity, command.clone())),
                        Action::Setpoint { .. }
                        | Action::Cover { .. }
                        | Action::Switch { .. }
                        | Action::Media { .. }
                        | Action::Speaker { .. }
                        | Action::Vacuum { .. }
                        | Action::Timer { .. }
                        | Action::CancelTimer { .. } => None,
                    }
                }
                let want = if *on {
                    Command::TurnOn {
                        brightness: None,
                        color: None,
                        effect: None,
                        color_temp: None,
                    }
                } else {
                    Command::TurnOff
                };
                let got: Vec<_> = actions.iter().map(command).collect();
                got.len() == ids.len()
                    && got
                        .iter()
                        .zip(ids.iter())
                        .all(|(g, id)| g.as_ref().is_some_and(|(e, c)| e == id && *c == want))
            }
            (LightsCmd(want, ids), Plan::Act { actions, .. }) => {
                actions.len() == ids.len()
                    && actions.iter().zip(ids.iter()).all(|(a, id)| {
                        matches!(a, Action::Light { entity, command } if entity == id && command == want)
                    })
            }
            (Setpoint(zone, value), Plan::Act { actions, .. }) => matches!(
                actions.as_slice(),
                [Action::Setpoint { zone: z, setpoint }] if z == zone && setpoint == value
            ),
            (Confirm(zone, value), Plan::Confirm { request, .. }) => {
                let mut yes = request.clone();
                yes.confirmed = true;
                matches!(
                    nidoo_assist::plan_request(&yes, &house),
                    Plan::Act { actions, .. } if matches!(
                        actions.as_slice(),
                        [Action::Setpoint { zone: z, setpoint }] if z == zone && setpoint == value
                    )
                )
            }
            (Covers(want, ids), Plan::Act { actions, .. }) => {
                actions.len() == ids.len()
                    && actions.iter().zip(ids.iter()).all(|(a, id)| {
                        matches!(a, Action::Cover { entity, command } if entity == id && command == want)
                    })
            }
            (Switches(want, ids), Plan::Act { actions, .. }) => {
                actions.len() == ids.len()
                    && actions.iter().zip(ids.iter()).all(|(a, id)| {
                        matches!(a, Action::Switch { entity, command } if entity == id && command == want)
                    })
            }
            (Media(id, action, query), Plan::Act { actions, .. }) => match actions.as_slice() {
                [Action::Media { entity, command }] if entity == id => match (command, query) {
                    (Command::MediaAction { action: a }, None) => a == action,
                    (Command::PlayMedia { query: q }, Some(want)) => {
                        *action == "play_media" && q == want
                    }
                    _ => false,
                },
                _ => false,
            },
            (Speaker(want), Plan::Act { actions, .. }) => {
                actions.len() == want.len()
                    && actions.iter().zip(want.iter()).all(|(a, (id, cmd))| {
                        matches!(a, Action::Speaker { entity, command } if entity == id && command == cmd)
                    })
            }
            (Vacuum(want, ids), Plan::Act { actions, .. }) => {
                actions.len() == ids.len()
                    && actions.iter().zip(ids.iter()).all(|(a, id)| {
                        let want = match *want {
                            "press" => Command::Press,
                            action => Command::VacuumAction {
                                action: action.into(),
                            },
                        };
                        matches!(a, Action::Vacuum { entity, command } if entity == id && *command == want)
                    })
            }
            (Answer(text), Plan::Answer { reply, .. }) => reply == text,
            (Ask(labels), Plan::Ask { choices, .. }) => {
                choices.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>() == *labels
            }
            (NotUnderstood, Plan::NotUnderstood { .. }) => true,
            _ => false,
        };
        if !ok {
            failures.push(format!("{sentence:?} → {got:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
