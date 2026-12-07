//! Learned shortcuts: a phrase that stands for a sentence the assistant already understands.
//!
//! Matching is on a normalised key, so case, accents, punctuation and `?` do not matter.

use crate::text::{Word, number_text, words};
use crate::view::AssistShortcut;
use nidoo_core::flow::Lang;

/// Longest phrase or meaning, in characters.
pub const MAX_LEN: usize = 200;
/// Most shortcuts kept.
pub const MAX_SHORTCUTS: usize = 200;

/// The matching key of a sentence: its folded words, numbers in one form, `?` dropped.
pub fn key(sentence: &str) -> String {
    let parts: Vec<String> = words(sentence)
        .into_iter()
        .filter_map(|w| match w {
            Word::Text(t) if t == "?" => None,
            Word::Text(t) => Some(t),
            Word::Number(n) => Some(number_text(n)),
            Word::Signed(n) => {
                let sign = if n < 0.0 { '-' } else { '+' };
                Some(format!("{sign}{}", number_text(n.abs())))
            }
        })
        .collect();
    parts.join(" ")
}

/// A stable id: 16 hex chars of FNV-1a 64 over `"{lang}:{key}"`.
pub fn shortcut_id(lang: Lang, key: &str) -> String {
    let code = match lang {
        Lang::Fr => "fr",
        Lang::En => "en",
    };
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in format!("{code}:{key}").bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The shortcut taught for this sentence in this language, if any.
pub fn find<'a>(
    shortcuts: &'a [AssistShortcut],
    lang: Lang,
    sentence: &str,
) -> Option<&'a AssistShortcut> {
    let wanted = key(sentence);
    shortcuts
        .iter()
        .find(|s| s.lang == lang && key(&s.phrase) == wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_ignores_case_accents_punctuation_and_question_mark() {
        assert_eq!(
            key("Il fait SOMBRE, dans le salon ?"),
            key("il fait sombre dans le salon")
        );
        assert_eq!(
            key("Il fait SOMBRE, dans le salon ?"),
            "il fait sombre dans le salon"
        );
    }

    #[test]
    fn key_reads_number_forms_alike() {
        assert_eq!(key("à 19,5"), key("a 19.5"));
    }

    #[test]
    fn key_keeps_the_sign() {
        assert_ne!(key("+1"), key("1"));
        assert_eq!(key("+1"), "+1");
    }

    #[test]
    fn key_differs_by_any_word() {
        assert_ne!(key("bonne nuit"), key("bonne nuit maison"));
    }

    #[test]
    fn id_is_stable_and_per_language() {
        assert_eq!(shortcut_id(Lang::Fr, "bonne nuit"), "098a6c32b07cdd8b");
        assert_ne!(
            shortcut_id(Lang::Fr, "bonne nuit"),
            shortcut_id(Lang::En, "bonne nuit")
        );
    }

    #[test]
    fn find_matches_by_key_and_language() {
        let l = vec![AssistShortcut {
            id: shortcut_id(Lang::Fr, &key("bonne nuit")),
            lang: Lang::Fr,
            phrase: "bonne nuit".into(),
            means: "éteins tout".into(),
            at: 1,
        }];
        assert_eq!(find(&l, Lang::Fr, "Bonne nuit !"), l.first());
        assert!(find(&l, Lang::En, "bonne nuit").is_none());
    }

    #[test]
    fn find_matches_on_the_phrase_not_the_stored_id() {
        let l = vec![AssistShortcut {
            id: "stale".into(),
            lang: Lang::Fr,
            phrase: "bonne nuit".into(),
            means: "éteins tout".into(),
            at: 1,
        }];
        assert_eq!(find(&l, Lang::Fr, "Bonne nuit !"), l.first());
    }
}
