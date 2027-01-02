//! The time, the date and timers: "quelle heure est-il ?", "quel jour sommes-nous ?", "mets un
//! minuteur de 10 minutes", "combien de temps reste-t-il ?", "annule le minuteur".
//!
//! Read before the house intents, and strictly: a sentence with a device word, or that is not
//! plainly one of these, is left to them.

use nidoo_core::flow::Lang;

use crate::intent::{Intent, TimerIntent};
use crate::lexicon::{Class, class_in};
use crate::text::Word;

/// The longest timer, in seconds.
pub const MAX_TIMER_S: u32 = 24 * 3600;

/// The words of one language this module reads.
struct Words {
    timer: &'static [&'static str],
    cancel: &'static [&'static str],
    remain: &'static [&'static str],
    hours: &'static [&'static str],
    minutes: &'static [&'static str],
    seconds: &'static [&'static str],
    /// "demi-heure", "half an hour".
    half: &'static [&'static str],
    /// "a minute", "an hour": an article that counts one.
    one: &'static [&'static str],
    /// "et demie", "and a half": a half of the unit before.
    and: &'static [&'static str],
    /// Words that may surround a timer sentence without changing it.
    filler: &'static [&'static str],
    /// The room words come after one of these ("dans la cuisine").
    room: &'static [&'static str],
    /// Words that, like the filler, the room linkers and a timer word, may come right after a
    /// duration: "1 heure et 30 sur le minuteur", "1 hour and 30 starting now".
    after: &'static [&'static str],
    /// The word of the hour of the day.
    time: &'static [&'static str],
    /// A question about the time or the date.
    asks: &'static [&'static str],
    day: &'static [&'static str],
    /// The other words a plain question about the time or the date may hold, besides the
    /// filler, `time`, `asks` and `day` words: any other word makes it another question ("à
    /// quelle heure se couche le soleil ?", "what's the weather today?").
    question: &'static [&'static str],
}

const FR: Words = Words {
    timer: &[
        "minuteur",
        "minuteurs",
        "minuterie",
        "timer",
        "timers",
        "chrono",
        "chronometre",
        "rebours",
    ],
    cancel: &[
        "annule",
        "annuler",
        "annulez",
        "arrete",
        "arreter",
        "arretez",
        "stop",
        "stoppe",
        "supprime",
        "supprimer",
        "enleve",
        "retire",
        "coupe",
        "eteins",
        "eteint",
    ],
    remain: &["reste", "restant", "restante", "restent"],
    hours: &["heure", "heures", "h"],
    minutes: &["minute", "minutes", "min", "mn"],
    seconds: &["seconde", "secondes", "sec", "s"],
    half: &["demi", "demie"],
    one: &[],
    and: &["et"],
    filler: &[
        "euh", "ok", "okay", "alors", "merci", "stp", "svp", "s", "il", "te", "vous", "plait",
        "un", "une", "le", "la", "l", "de", "d", "du", "pour", "peux", "tu", "pourrais", "moi",
        "me", "m", "nouveau", "petit",
    ],
    room: &["dans", "au", "a", "chez"],
    after: &[
        "sur",
        "en",
        "maintenant",
        "des",
        "tout",
        "merci",
        "stp",
        "svp",
        "s",
    ],
    time: &["heure"],
    asks: &[
        "quelle", "quel", "?", "as", "avez", "donne", "donner", "donnez", "dis", "sais",
    ],
    day: &["jour", "date"],
    question: &[
        "est",
        "t",
        "c",
        "ce",
        "qu",
        "que",
        "pouvez",
        "en",
        "moment",
        "deja",
        "quoi",
        "as",
        "avez",
        "dire",
        "dites",
        "sais",
        "savez",
        "on",
        "nous",
        "sommes",
        "combien",
        "maintenant",
        "actuellement",
        "exactement",
        "precisement",
        "aujourd",
        "hui",
        "aujourdhui",
        "semaine",
        "bonjour",
        "salut",
    ],
};

const EN: Words = Words {
    timer: &["timer", "timers", "countdown"],
    cancel: &["cancel", "stop", "delete", "remove", "clear", "kill", "end"],
    remain: &["left", "remaining", "remain"],
    hours: &["hour", "hours", "hr", "hrs", "h"],
    minutes: &["minute", "minutes", "min", "mins"],
    seconds: &["second", "seconds", "sec", "secs", "s"],
    half: &["half"],
    one: &["a", "an"],
    and: &["and"],
    filler: &[
        "um", "uh", "ok", "okay", "please", "thanks", "hey", "a", "an", "the", "for", "of", "me",
        "can", "could", "you", "new", "my",
    ],
    room: &["in", "at"],
    after: &["on", "now", "right", "starting", "from", "to", "thanks"],
    time: &["time"],
    asks: &["what", "whats", "which", "?", "tell", "give", "the", "got"],
    day: &["day", "date", "today"],
    question: &[
        "is",
        "it",
        "s",
        "do",
        "you",
        "have",
        "know",
        "at",
        "moment",
        "now",
        "right",
        "currently",
        "exactly",
        "current",
        "todays",
        "week",
        "hi",
        "hello",
    ],
};

fn words_of(lang: Lang) -> &'static Words {
    match lang {
        Lang::Fr => &FR,
        Lang::En => &EN,
    }
}

/// The time, the date or a timer the sentence asks for; `None` leaves it to the house intents.
pub fn parse(words: &[Word], lang: Lang) -> Option<Intent> {
    let w = words_of(lang);
    let has = |list: &[&str]| {
        words
            .iter()
            .any(|x| x.text().is_some_and(|t| list.contains(&t)))
    };
    let timer = has(w.timer);
    // A device word makes it a house sentence ("allume la lumière dans 10 minutes" is not a
    // timer, and not understood), and so does a word about how warm it is or about outdoors
    // when no timer is named ("il fait combien dans le salon à cette heure ?", "how cold is it
    // outside today?"); with one it is a timer still ("when does the timer run out?", "minuteur
    // de 10 minutes pour le chocolat chaud").
    let house_word = words
        .iter()
        .filter_map(Word::text)
        .any(|t| match class_in(t, lang) {
            Some(Class::Fait | Class::Cold | Class::Hot | Class::Outdoor) => !timer,
            class => matches!(
                class,
                Some(
                    Class::Light
                        | Class::LightNamed
                        | Class::Cover
                        | Class::Heating
                        | Class::Temperature
                        | Class::Degree
                        | Class::Tv
                        | Class::Plug
                        | Class::Vacuum
                        | Class::Media
                        | Class::Sound
                        | Class::OtherDevice
                        | Class::Negation
                )
            ),
        });
    if house_word {
        return None;
    }
    let duration = duration(words, w);
    if timer || duration.is_some() {
        if has(w.cancel) {
            return timer.then_some(Intent::Timer(TimerIntent::Cancel));
        }
        if let Some((secs, used)) = duration {
            let room = room_words(words, w, &used);
            // With no timer word, only a duration said on its own ("dix minutes").
            let bare = words
                .iter()
                .enumerate()
                .all(|(i, x)| used.contains(&i) || x.text().is_some_and(|t| w.filler.contains(&t)));
            if !timer && !bare {
                return None;
            }
            if !(1..=MAX_TIMER_S).contains(&secs) {
                return Some(Intent::Timer(TimerIntent::Range));
            }
            return Some(Intent::Timer(TimerIntent::Start { secs, room }));
        }
        if has(w.remain) || has(&["combien", "how", "?"]) {
            return Some(Intent::Timer(TimerIntent::Remaining));
        }
        return Some(Intent::Timer(TimerIntent::Hint));
    }
    // "combien de temps reste-t-il ?", "how much time is left?"
    if has(w.remain) && has(&["temps", "time", "long"]) {
        return Some(Intent::Timer(TimerIntent::Remaining));
    }
    let number = words.iter().any(|x| !matches!(x, Word::Text(_)));
    if number {
        return None;
    }
    let plain = words.iter().filter_map(Word::text).all(|t| {
        [w.filler, w.question, w.time, w.asks, w.day]
            .iter()
            .any(|list| list.contains(&t))
    });
    if !plain {
        return None;
    }
    if has(w.time) && has(w.asks) {
        return Some(Intent::Time);
    }
    // "quel jour sommes-nous ?", "on est le combien ?", "what's the date?"
    let day = has(w.day) && has(w.asks);
    // "c'est le combien ?" is the date; "c'est combien ?" is not.
    let le_combien = words
        .windows(2)
        .any(|p| p[0].is("le") && p[1].is("combien"));
    let combien = lang == Lang::Fr
        && has(&["combien"])
        && (has(&["sommes"])
            || (has(&["on"]) && has(&["est"]))
            || (le_combien && has(&["c"]) && has(&["est"])));
    if day || combien {
        return Some(Intent::Date);
    }
    None
}

/// A duration said in the sentence, in seconds, and the indexes of the words that said it:
/// "10 minutes", "1 heure 30", "une heure et demie", "une demi-heure", "an hour and a half",
/// "2 min 30 s". `None` when no unit is said with a number.
fn duration(words: &[Word], w: &Words) -> Option<(u32, Vec<usize>)> {
    let unit = |i: usize| -> Option<f64> {
        let t = words.get(i)?.text()?;
        if w.hours.contains(&t) {
            Some(3600.0)
        } else if w.minutes.contains(&t) {
            Some(60.0)
        } else if w.seconds.contains(&t)
            // The "s" of "s'il te plaît" is not one.
            && !(t == "s" && words.get(i + 1).and_then(Word::text) == Some("il"))
        {
            Some(1.0)
        } else {
            None
        }
    };
    let text = |i: usize| words.get(i).and_then(Word::text);
    let mut total = 0.0;
    let mut used = Vec::new();
    // The unit said last and the index right after it, or after an "et"/"and" that follows it: a
    // bare number there, and only there, counts in the next smaller unit ("1 h 30", "1 h et 30").
    // One said later is another matter ("10 minutes pour une pizza").
    let mut last: Option<(f64, usize)> = None;
    let mut i = 0;
    while i < words.len() {
        match &words[i] {
            Word::Number(n) => {
                if let Some(u) = unit(i + 1) {
                    total += n * u;
                    used.extend([i, i + 1]);
                    i += 2;
                    last = Some((u, i));
                    // "une heure et demie"
                    if text(i).is_some_and(|t| w.and.contains(&t)) {
                        let mut j = i + 1;
                        if text(j).is_some_and(|t| w.one.contains(&t)) {
                            j += 1;
                        }
                        if text(j).is_some_and(|t| w.half.contains(&t)) {
                            total += u / 2.0;
                            used.extend(i..=j);
                            i = j + 1;
                        } else {
                            // "2 minutes et 30": the bare number comes after the "et".
                            last = Some((u, i + 1));
                        }
                    }
                    continue;
                }
                // After "et"/"and", only a number that ends the duration: "1 h et 30 dans la
                // cuisine", "1 h et 30 sur le minuteur", not "10 minutes et un rappel" or "10
                // minutes and 1 more".
                let after_and = i > 0 && text(i - 1).is_some_and(|t| w.and.contains(&t));
                let ends = match words.get(i + 1) {
                    None => true,
                    Some(x) => x.text().is_some_and(|t| {
                        t == "?"
                            || [w.filler, w.room, w.after, w.timer]
                                .iter()
                                .any(|list| list.contains(&t))
                    }),
                };
                // "10 minutes et un minuteur de 5 minutes": that "un" is the next timer's article.
                let article =
                    after_and && *n == 1.0 && text(i + 1).is_some_and(|t| w.timer.contains(&t));
                if let Some((u, at)) = last
                    && at == i
                    && u > 1.0
                    && (!after_and || ends)
                    && !article
                {
                    total += n * u / 60.0;
                    used.push(i);
                    // "une heure et 30": the "et" before it is part of the duration.
                    if text(i - 1).is_some_and(|t| w.and.contains(&t)) {
                        used.push(i - 1);
                    }
                }
                last = None;
            }
            Word::Text(t) if w.one.contains(&t.as_str()) && unit(i + 1).is_some() => {
                // "an hour", "a minute"
                let u = unit(i + 1).unwrap_or(0.0);
                total += u;
                used.extend([i, i + 1]);
                i += 2;
                last = Some((u, i));
                if text(i).is_some_and(|t| w.and.contains(&t))
                    && text(i + 1).is_some_and(|t| w.one.contains(&t))
                    && text(i + 2).is_some_and(|t| w.half.contains(&t))
                {
                    total += u / 2.0;
                    used.extend(i..=i + 2);
                    i += 3;
                } else if text(i).is_some_and(|t| w.and.contains(&t)) {
                    // "an hour and 30"
                    last = Some((u, i + 1));
                }
                continue;
            }
            Word::Text(t) if w.half.contains(&t.as_str()) => {
                // "une demi-heure", "half an hour", "half a minute"
                let mut j = i + 1;
                if text(j).is_some_and(|t| w.one.contains(&t)) {
                    j += 1;
                }
                if let Some(u) = unit(j) {
                    total += u / 2.0;
                    used.extend(i..=j);
                    // "une demi-heure": the article before it is part of it.
                    if i > 0 && matches!(words[i - 1], Word::Number(n) if n == 1.0) {
                        used.push(i - 1);
                    }
                    i = j + 1;
                    last = Some((u, i));
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if used.is_empty() {
        return None;
    }
    used.sort_unstable();
    used.dedup();
    Some((total.round() as u32, used))
}

/// The words after a room linker that are not part of the duration: "dans la cuisine".
fn room_words(words: &[Word], w: &Words, used: &[usize]) -> Vec<String> {
    let Some(at) = words
        .iter()
        .enumerate()
        .position(|(i, x)| !used.contains(&i) && x.text().is_some_and(|t| w.room.contains(&t)))
    else {
        return Vec::new();
    };
    words
        .iter()
        .enumerate()
        .skip(at + 1)
        .filter(|(i, _)| !used.contains(i))
        .filter_map(|(_, x)| x.text())
        .filter(|t| !w.filler.contains(t) && !w.timer.contains(t) && *t != "?")
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::words;

    fn fr(s: &str) -> Option<Intent> {
        parse(&words(s), Lang::Fr)
    }

    fn en(s: &str) -> Option<Intent> {
        parse(&words(s), Lang::En)
    }

    fn start(secs: u32) -> Option<Intent> {
        Some(Intent::Timer(TimerIntent::Start {
            secs,
            room: Vec::new(),
        }))
    }

    #[test]
    fn timers_in_french() {
        assert_eq!(fr("mets un minuteur de 10 minutes"), start(600));
        assert_eq!(fr("Minuteur 5 minutes."), start(300));
        assert_eq!(fr("lance un minuteur de dix minutes"), start(600));
        assert_eq!(fr("minuteur d'une heure"), start(3600));
        assert_eq!(fr("minuteur 1 heure 30"), start(5400));
        assert_eq!(fr("minuteur une heure et demie"), start(5400));
        assert_eq!(fr("mets un minuteur d'une demi-heure"), start(1800));
        assert_eq!(fr("minuteur 2 min 30"), start(150));
        // A bare number after "et" still counts in the next smaller unit.
        assert_eq!(fr("minuteur d'une heure et 30"), start(5400));
        assert_eq!(fr("minuteur de 2 minutes et 30"), start(150));
        assert_eq!(fr("minuteur 1 heure et 30 minutes"), start(5400));
        // A number said later is not part of the duration.
        assert_eq!(fr("minuteur d'une heure pour un gâteau"), start(3600));
        assert_eq!(
            fr("mets un minuteur de 10 minutes pour une pizza"),
            start(600)
        );
        assert_eq!(fr("minuteur de 2 minutes pour 1 œuf"), start(120));
        assert_eq!(fr("minuteur de 45 secondes"), start(45));
        assert_eq!(
            fr("peux-tu mettre un minuteur de 3 minutes s'il te plaît"),
            start(180)
        );
    }

    #[test]
    fn timers_in_english() {
        assert_eq!(en("set a timer for 10 minutes"), start(600));
        assert_eq!(en("Ten minutes."), start(600));
        assert_eq!(en("timer 5 minutes"), start(300));
        assert_eq!(en("set a timer for an hour"), start(3600));
        assert_eq!(en("start a timer for half an hour"), start(1800));
        assert_eq!(en("set a timer for an hour and a half"), start(5400));
        assert_eq!(en("timer for an hour and 30"), start(5400));
        assert_eq!(en("timer for 2 minutes and 30"), start(150));
        assert_eq!(en("10 minute timer"), start(600));
    }

    #[test]
    fn a_bare_duration_is_a_timer() {
        assert_eq!(fr("Dix minutes."), start(600));
        assert_eq!(fr("euh 5 minutes"), start(300));
        assert_eq!(fr("attends 5 minutes"), None);
    }

    #[test]
    fn a_room_after_the_duration() {
        assert_eq!(
            fr("mets un minuteur de 10 minutes dans la cuisine"),
            Some(Intent::Timer(TimerIntent::Start {
                secs: 600,
                room: vec!["cuisine".into()],
            }))
        );
    }

    #[test]
    fn out_of_range() {
        assert_eq!(
            fr("minuteur de 30 heures"),
            Some(Intent::Timer(TimerIntent::Range))
        );
    }

    #[test]
    fn remaining_and_cancel() {
        let remaining = Some(Intent::Timer(TimerIntent::Remaining));
        let cancel = Some(Intent::Timer(TimerIntent::Cancel));
        assert_eq!(fr("combien de temps reste-t-il ?"), remaining);
        assert_eq!(fr("il reste combien sur le minuteur ?"), remaining);
        assert_eq!(fr("minuteur ?"), remaining);
        assert_eq!(en("how much time is left?"), remaining);
        assert_eq!(en("how long left on the timer"), remaining);
        assert_eq!(fr("annule le minuteur"), cancel);
        assert_eq!(fr("arrête le minuteur"), cancel);
        assert_eq!(en("cancel the timer"), cancel);
        assert_eq!(en("stop the timer"), cancel);
    }

    #[test]
    fn a_timer_with_no_duration_gets_a_hint() {
        assert_eq!(
            fr("mets un minuteur"),
            Some(Intent::Timer(TimerIntent::Hint))
        );
    }

    #[test]
    fn the_time() {
        for s in [
            "quelle heure est-il ?",
            "il est quelle heure",
            "Quelle heure il est ?",
            "t'as l'heure ?",
        ] {
            assert_eq!(fr(s), Some(Intent::Time), "{s}");
        }
        for s in ["what time is it?", "what's the time", "tell me the time"] {
            assert_eq!(en(s), Some(Intent::Time), "{s}");
        }
    }

    #[test]
    fn the_date() {
        for s in [
            "quel jour sommes-nous ?",
            "on est quel jour",
            "quelle est la date ?",
            "on est le combien ?",
        ] {
            assert_eq!(fr(s), Some(Intent::Date), "{s}");
        }
        for s in [
            "what day is it?",
            "what's the date today",
            "what's today's date?",
        ] {
            assert_eq!(en(s), Some(Intent::Date), "{s}");
        }
    }

    #[test]
    fn house_sentences_are_left_alone() {
        for s in [
            "allume la lumière dans 10 minutes",
            "mets le chauffage pendant 2 heures",
            "monte le son",
            "règle la chambre à 19",
            "il fait combien dehors ?",
            "quelle température dans le salon ?",
            "éteins la lumière du salon",
            "joue un été avec toi",
            "mets le salon à 20",
            "il fait combien dans le salon à cette heure ?",
            "il fait chaud dans le salon à cette heure ?",
            "il fait froid à cette heure ?",
            "est-ce qu'il fait combien dans le salon ?",
        ] {
            assert_eq!(fr(s), None, "{s}");
        }
        for s in [
            "what's the temperature today?",
            "turn off the lights",
            "how cold is it outside today?",
            "how warm is the living room today?",
            "how hot is it at this time?",
            "what's it like outside today?",
        ] {
            assert_eq!(en(s), None, "{s}");
        }
    }

    /// The French "s" of "s'il te plaît" is not a seconds unit.
    #[test]
    fn s_il_te_plait_is_not_seconds() {
        assert_eq!(
            fr("minuteur 3 s'il te plaît"),
            Some(Intent::Timer(TimerIntent::Hint))
        );
        assert_eq!(fr("minuteur de 3 s"), start(3));
        assert_eq!(fr("minuteur de 5 minutes s'il te plaît"), start(300));
        assert_eq!(fr("minuteur de 2 minutes et 30 s'il te plaît"), start(150));
    }

    /// Only a plain question about the time or the date is answered with it.
    #[test]
    fn other_questions_are_not_the_time_or_the_date() {
        for s in [
            "le salon est à combien ?",
            "c'est combien la consommation ?",
            "à quelle heure se couche le soleil ?",
            "quelle heure est le rendez-vous ?",
        ] {
            assert_eq!(fr(s), None, "{s}");
        }
        for s in [
            "what time does the sun set?",
            "what's the weather today?",
            "what day is the bin collection?",
        ] {
            assert_eq!(en(s), None, "{s}");
        }
        for s in [
            "tu peux me dire quelle heure il est ?",
            "c'est quoi l'heure ?",
            "il est quelle heure maintenant ?",
        ] {
            assert_eq!(fr(s), Some(Intent::Time), "{s}");
        }
        for s in [
            "quel jour on est aujourd'hui ?",
            "on est quel jour de la semaine ?",
            "nous sommes le combien ?",
        ] {
            assert_eq!(fr(s), Some(Intent::Date), "{s}");
        }
        for s in ["do you know what time it is?", "what time is it now"] {
            assert_eq!(en(s), Some(Intent::Time), "{s}");
        }
        assert_eq!(en("what day is it today?"), Some(Intent::Date));
    }

    /// The ordinary words that carry a question about the time or the date do not hide it.
    #[test]
    fn carrier_words_around_the_time_and_the_date() {
        for s in [
            "est-ce que tu as l'heure ?",
            "est-ce que tu sais quelle heure il est ?",
            "peux-tu me donner l'heure ?",
            "peux-tu me donner l'heure",
            "pouvez-vous me donner l'heure ?",
            "il est quelle heure en ce moment ?",
        ] {
            assert_eq!(fr(s), Some(Intent::Time), "{s}");
        }
        for s in [
            "have you got the time?",
            "do you have the time?",
            "do you have the time",
            "what time is it at the moment?",
        ] {
            assert_eq!(en(s), Some(Intent::Time), "{s}");
        }
        for s in [
            "c'est le combien aujourd'hui ?",
            "c'est le combien ?",
            "on est quel jour déjà ?",
        ] {
            assert_eq!(fr(s), Some(Intent::Date), "{s}");
        }
        for s in ["which day is it?", "which day is it"] {
            assert_eq!(en(s), Some(Intent::Date), "{s}");
        }
        // Still not a price or a reading.
        assert_eq!(fr("c'est combien ?"), None);
        assert_eq!(fr("c'est combien la consommation en ce moment ?"), None);
        assert_eq!(en("do you have the weather?"), None);
    }

    /// A word that is not part of the duration may follow the bare number after "et"/"and".
    #[test]
    fn a_count_after_and_before_the_rest_of_the_sentence() {
        assert_eq!(fr("mets 1 heure et 30 sur le minuteur"), start(5400));
        assert_eq!(fr("mets 2 minutes et 30 sur le minuteur"), start(150));
        assert_eq!(
            fr("lance le minuteur pour 1 heure et 30 maintenant"),
            start(5400)
        );
        assert!(matches!(
            fr("un minuteur de 1 heure et 30 en cuisine"),
            Some(Intent::Timer(TimerIntent::Start { secs: 5400, .. }))
        ));
        assert_eq!(fr("1 heure et 30 minuteur"), start(5400));
        assert_eq!(en("a 1 hour and 30 timer"), start(5400));
        assert_eq!(en("set the timer to 1 hour and 30 now"), start(5400));
        assert_eq!(en("timer for 2 minutes and 30 starting now"), start(150));
        assert_eq!(en("put 1 hour and 30 on the timer"), start(5400));
    }

    /// A word about warmth or outdoors does not hide a timer sentence.
    #[test]
    fn a_weather_word_in_a_timer_sentence() {
        let remaining = Some(Intent::Timer(TimerIntent::Remaining));
        assert_eq!(en("when does the timer run out?"), remaining);
        assert_eq!(en("how long until the timer runs out?"), remaining);
        assert_eq!(en("cool, set a timer for 5 minutes"), start(300));
        assert_eq!(
            en("set a timer for 5 minutes for the hot chocolate"),
            start(300)
        );
        assert_eq!(
            fr("minuteur de 10 minutes pour le chocolat chaud"),
            start(600)
        );
        assert_eq!(fr("minuteur de 10 minutes dehors"), start(600));
        // A device word still makes it a house sentence.
        assert_eq!(fr("minuteur pour le chauffage de 10 minutes"), None);
    }

    /// After "et"/"and", only a number that ends the duration counts in the smaller unit.
    #[test]
    fn a_count_after_and_is_not_part_of_the_duration() {
        assert_eq!(fr("minuteur de 10 minutes et un rappel"), start(600));
        assert_eq!(fr("minuteur de 10 minutes et 2 oeufs"), start(600));
        assert_eq!(en("timer for 10 minutes and 1 more"), start(600));
        assert_eq!(
            fr("minuteur de 10 minutes et un autre de 5 minutes"),
            start(900)
        );
        // The "un" before the next timer word is its article, not one more second.
        assert_eq!(
            fr("mets un minuteur de 10 minutes et un minuteur de 5 minutes"),
            start(900)
        );
        assert_eq!(
            en("set a timer for 10 minutes and a timer for 5 minutes"),
            start(900)
        );
        assert_eq!(fr("minuteur 1 heure et 30 ?"), start(5400));
        assert_eq!(en("timer for 2 minutes and 30 please"), start(150));
        assert_eq!(
            fr("minuteur d'une heure et 30 dans la cuisine"),
            Some(Intent::Timer(TimerIntent::Start {
                secs: 5400,
                room: vec!["cuisine".into()],
            }))
        );
    }

    /// A temperature question that names the hour or the day is still read as one.
    #[test]
    fn temperature_questions_stay_temperature_questions() {
        let read = |s: &str, lang: Lang| {
            let ws = words(s);
            parse(&ws, lang).or_else(|| crate::intent::parse_in(&ws, lang))
        };
        for s in [
            "il fait combien dans le salon à cette heure ?",
            "il fait chaud dans le salon à cette heure ?",
            "est-ce qu'il fait combien dans le salon ?",
        ] {
            assert!(
                matches!(read(s, Lang::Fr), Some(Intent::ReadTemp { .. })),
                "{s}"
            );
        }
        for s in [
            "how cold is it outside today?",
            "how warm is the living room today?",
            "how hot is it at this time?",
        ] {
            assert!(
                matches!(read(s, Lang::En), Some(Intent::ReadTemp { .. })),
                "{s}"
            );
        }
    }
}
