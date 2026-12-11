//! The language a sentence is written in, whatever the language of the screen.

use nidoo_core::flow::Lang;

use crate::intent::play_by_name_in;
use crate::text::words;

/// Words only English sentences use. Words both languages share ("pause", "on", "a") or that
/// name a room ("salon", "bureau") are left out.
const ENGLISH: &[&str] = &[
    "the",
    "what",
    "whats",
    "is",
    "are",
    "it",
    "how",
    "turn",
    "switch",
    "off",
    "of",
    "in",
    "to",
    "please",
    "set",
    "light",
    "lights",
    "lamp",
    "open",
    "close",
    "all",
    "everything",
    "up",
    "down",
    "bit",
    "little",
    "can",
    "could",
    "you",
    "next",
    "previous",
    "song",
    "track",
    "volume",
    "heating",
    "heat",
    "outside",
    "warm",
    "cold",
    "hot",
    "shutters",
    "blinds",
    "vacuum",
    "start",
    "send",
    "back",
    "home",
    "mute",
    "unmute",
    "make",
    "raise",
    "lower",
    "degrees",
    "percent",
    "and",
    "my",
    "me",
    "for",
    "at",
    "playing",
    "music",
    "sound",
    "skip",
    "resume",
    "yes",
    "no",
    "this",
    "there",
    "its",
    "much",
    "anything",
    "don",
    "dont",
];

/// Words only French sentences use. "temperature" is not one: both languages fold to it.
const FRENCH: &[&str] = &[
    "le",
    "la",
    "les",
    "l",
    "du",
    "de",
    "des",
    "d",
    "au",
    "aux",
    "un",
    "une",
    "dans",
    "est",
    "il",
    "fait",
    "quel",
    "quelle",
    "quels",
    "quelles",
    "combien",
    "allume",
    "allumer",
    "eteins",
    "eteindre",
    "ouvre",
    "ouvrir",
    "ferme",
    "fermer",
    "monte",
    "baisse",
    "mets",
    "met",
    "passe",
    "regle",
    "lance",
    "aspire",
    "renvoie",
    "coupe",
    "remets",
    "lumiere",
    "lumieres",
    "lampe",
    "volets",
    "volet",
    "chauffage",
    "aspirateur",
    "son",
    "chanson",
    "suivante",
    "precedente",
    "musique",
    "tout",
    "tous",
    "toutes",
    "peu",
    "plait",
    "stp",
    "svp",
    "et",
    "en",
    "sur",
    "pour",
    "moi",
    "qu",
    "que",
    "ce",
    "cette",
    "dehors",
    "oui",
    "non",
    "chaud",
    "froid",
    "degres",
    "peux",
    "tu",
    "vous",
    "merci",
    "ne",
    "pas",
    "ai",
    "ca",
    "trop",
    "mis",
];

/// The language `sentence` is written in: `asked` (the screen's) unless the sentence plainly
/// reads as the other one. A play order keeps the language whose "play" word starts it, since
/// a title can be in either; otherwise the other language must count strictly more of its own
/// words, so a tie, or a sentence of names and numbers, stays in `asked`.
///
/// The words of a room or device name are counted too ("lampe de la cuisine on"): a caller
/// falls back to `asked` when the language found here does not understand the sentence.
pub fn sentence_lang(sentence: &str, asked: Lang) -> Lang {
    let other = match asked {
        Lang::Fr => Lang::En,
        Lang::En => Lang::Fr,
    };
    if play_by_name_in(sentence, asked).is_some() {
        return asked;
    }
    if play_by_name_in(sentence, other).is_some() {
        return other;
    }
    let ws = words(sentence);
    let count = |list: &[&str]| {
        ws.iter()
            .filter_map(|w| w.text())
            .filter(|w| list.contains(w))
            .count()
    };
    let (en, fr) = (count(ENGLISH), count(FRENCH));
    let (mine, theirs) = match asked {
        Lang::Fr => (fr, en),
        Lang::En => (en, fr),
    };
    if theirs > mine { other } else { asked }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_english_question_on_a_french_screen_is_english() {
        assert_eq!(
            sentence_lang("What is the temperature of living room?", Lang::Fr),
            Lang::En
        );
        assert_eq!(
            sentence_lang("turn on the lights in the salon", Lang::Fr),
            Lang::En
        );
        assert_eq!(sentence_lang("how cold is it outside?", Lang::Fr), Lang::En);
        assert_eq!(sentence_lang("yes please", Lang::Fr), Lang::En);
    }

    #[test]
    fn a_french_question_on_an_english_screen_is_french() {
        assert_eq!(
            sentence_lang("quelle est la température du salon ?", Lang::En),
            Lang::Fr
        );
        assert_eq!(sentence_lang("éteins tout", Lang::En), Lang::Fr);
        assert_eq!(
            sentence_lang("il fait combien dehors ?", Lang::En),
            Lang::Fr
        );
    }

    #[test]
    fn the_screen_language_keeps_what_it_reads() {
        for s in [
            "allume la lumière de la cuisine",
            "mets le salon à 25",
            "mets le chauffage à 20",
            "passe le salon en rouge",
            "il fait sombre ici",
            "baisse un peu le chauffage",
            "ouvre les volets à 30 %",
            "coupe le son de la cuisine",
            "qu'est-ce qu'on écoute ?",
        ] {
            assert_eq!(sentence_lang(s, Lang::Fr), Lang::Fr, "{s}");
        }
        for s in [
            "turn on the kitchen lights",
            "set the heating to 20",
            "turn the heat down a bit",
            "open the shutters to 30%",
        ] {
            assert_eq!(sentence_lang(s, Lang::En), Lang::En, "{s}");
        }
    }

    /// "température" folds to the English word: it tells nothing of the language.
    #[test]
    fn temperature_alone_stays_in_the_screen_language() {
        for s in [
            "salon temperature",
            "temperature salon",
            "kitchen temperature",
            "living room temperature?",
            "bedroom temperature",
            "temperature?",
            "temperature",
            "température",
        ] {
            assert_eq!(sentence_lang(s, Lang::En), Lang::En, "{s}");
            assert_eq!(sentence_lang(s, Lang::Fr), Lang::Fr, "{s}");
        }
    }

    #[test]
    fn names_and_numbers_stay_in_the_screen_language() {
        for s in ["salon", "bonne nuit", "20", "pause", "Bureau !", ""] {
            assert_eq!(sentence_lang(s, Lang::Fr), Lang::Fr, "{s}");
            assert_eq!(sentence_lang(s, Lang::En), Lang::En, "{s}");
        }
    }

    /// Every sentence of the parser tests, in the parsers' test files.
    fn sentences(src: &str) -> Vec<&str> {
        ["p(\"", "m(\""]
            .iter()
            .flat_map(|call| src.match_indices(call).map(|(i, c)| i + c.len()))
            .filter_map(|start| src[start..].find('"').map(|end| &src[start..start + end]))
            .collect()
    }

    /// The screen language never loses a sentence its parser is tested on.
    #[test]
    fn no_tested_sentence_leaves_its_language() {
        let fr = sentences(include_str!("intent/tests.rs"));
        let en = sentences(include_str!("intent/english.rs"));
        assert!(fr.len() > 100 && en.len() > 50, "{} {}", fr.len(), en.len());
        for s in fr {
            assert_eq!(sentence_lang(s, Lang::Fr), Lang::Fr, "{s}");
        }
        for s in en {
            assert_eq!(sentence_lang(s, Lang::En), Lang::En, "{s}");
        }
    }

    #[test]
    fn a_title_does_not_change_the_language() {
        assert_eq!(sentence_lang("joue Shape of You", Lang::Fr), Lang::Fr);
        assert_eq!(sentence_lang("joue Shape of You", Lang::En), Lang::Fr);
        assert_eq!(
            sentence_lang("can you play Les Feuilles mortes please", Lang::Fr),
            Lang::En
        );
    }
}
