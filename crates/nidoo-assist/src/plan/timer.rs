//! The time, the date and timers.

use chrono::{DateTime, Datelike, NaiveDateTime, Timelike};

use super::speaker::speaker_room;
use super::{Action, Done, Plan, Request, answer, say};
use crate::house::House;
use crate::intent::TimerIntent;
use crate::reply::duration_in;
use crate::view::Trace;
use nidoo_core::flow::Lang;

/// The house's local time now.
fn local(house: &House) -> NaiveDateTime {
    let secs = i64::try_from(house.now).unwrap_or(0) + i64::from(house.utc_offset_s);
    DateTime::from_timestamp(secs, 0)
        .unwrap_or_default()
        .naive_utc()
}

fn trace(intent: &str) -> Trace {
    Trace {
        intent: Some(intent.into()),
        ..Default::default()
    }
}

/// "Il est 14 h 05.", "It's 2:05 PM."
pub(super) fn time(house: &House) -> Plan {
    let t = local(house);
    let (h, m) = (t.hour(), t.minute());
    let reply = match house.lang {
        Lang::Fr => format!("Il est {h} h {m:02}."),
        Lang::En => {
            let (h12, half) = match h {
                0 => (12, "AM"),
                1..=11 => (h, "AM"),
                12 => (12, "PM"),
                _ => (h - 12, "PM"),
            };
            format!("It's {h12}:{m:02} {half}.")
        }
    };
    answer(reply, trace("time"))
}

const DAYS_FR: [&str; 7] = [
    "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche",
];
const MONTHS_FR: [&str; 12] = [
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];
const DAYS_EN: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTHS_EN: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// "Nous sommes le samedi 2 janvier.", "It's Saturday, January 2."
pub(super) fn date(house: &House) -> Plan {
    let t = local(house);
    let weekday = t.weekday().num_days_from_monday() as usize;
    let month = t.month0() as usize;
    let day = t.day();
    let reply = match house.lang {
        Lang::Fr => {
            let day = if day == 1 {
                "1er".to_string()
            } else {
                day.to_string()
            };
            format!(
                "Nous sommes le {} {day} {}.",
                DAYS_FR[weekday], MONTHS_FR[month]
            )
        }
        Lang::En => format!("It's {}, {} {day}.", DAYS_EN[weekday], MONTHS_EN[month]),
    };
    answer(reply, trace("date"))
}

pub(super) fn timer(req: &Request, what: &TimerIntent, house: &House) -> Plan {
    match what {
        TimerIntent::Start { secs, room } => {
            let mut trace = trace("timer_start");
            trace.value = Some(duration_in(*secs, house.lang));
            let (area, how) = match speaker_room(req, room, "volume", house) {
                Ok(found) => found,
                Err(plan) => return (*plan).with_trace(trace),
            };
            trace.room = Some(area.clone());
            trace.room_how = Some(how);
            Plan::Act {
                actions: vec![Action::Timer {
                    area: area.clone(),
                    secs: *secs,
                }],
                done: Done::Timer { area, secs: *secs },
                trace,
            }
        }
        TimerIntent::Remaining => {
            let left: Vec<String> = house
                .timers
                .iter()
                .map(|t| duration_in(rounded_left(t.ends_at, house.now), house.lang))
                .collect();
            let reply = match (left.as_slice(), house.lang) {
                ([], _) => no_timer(house),
                ([one], Lang::Fr) => format!("Il reste {one}."),
                ([one], Lang::En) => format!("{one} left."),
                (many, lang) => {
                    let (last, rest) = many.split_last().unwrap_or((&many[0], &[]));
                    match lang {
                        Lang::Fr => format!(
                            "{} minuteurs : il reste {} et {last}.",
                            many.len(),
                            rest.join(", ")
                        ),
                        Lang::En => format!(
                            "{} timers: {} and {last} left.",
                            many.len(),
                            rest.join(", ")
                        ),
                    }
                }
            };
            answer(reply, trace("timer_remaining"))
        }
        TimerIntent::Cancel => {
            if house.timers.is_empty() {
                return answer(no_timer(house), trace("timer_cancel"));
            }
            let mut trace = trace("timer_cancel");
            trace.entities = house.timers.iter().map(|t| t.id.clone()).collect();
            Plan::Act {
                actions: house
                    .timers
                    .iter()
                    .map(|t| Action::CancelTimer { id: t.id.clone() })
                    .collect(),
                done: Done::TimersCancelled {
                    count: house.timers.len(),
                },
                trace,
            }
        }
        TimerIntent::Hint => answer(
            say(
                house,
                "Pour un minuteur, dites par exemple « mets un minuteur de 10 minutes ».",
                "For a timer, say for example \"set a timer for 10 minutes\".",
            ),
            trace("timer_hint"),
        ),
        TimerIntent::Range => answer(
            say(
                house,
                "Un minuteur va de 1 seconde à 24 heures.",
                "A timer goes from 1 second to 24 hours.",
            ),
            trace("timer_range"),
        ),
    }
}

/// The seconds left, rounded to the minute past ten minutes: "il reste 4 minutes 12 secondes",
/// but "il reste 52 minutes".
fn rounded_left(ends_at: u64, now: u64) -> u32 {
    let left = u32::try_from(ends_at.saturating_sub(now)).unwrap_or(u32::MAX);
    if left > 600 {
        left.div_ceil(60) * 60
    } else {
        left
    }
}

fn no_timer(house: &House) -> String {
    say(house, "Aucun minuteur en cours.", "No timer running.")
}
