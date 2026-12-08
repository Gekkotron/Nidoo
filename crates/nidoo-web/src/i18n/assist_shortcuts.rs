//! FR/EN text: Settings → Assistant → Shortcuts. The Teach, Means and Cancel words come from the
//! Assistant page's table.

use super::*;

/// A fixed word or sentence of the Shortcuts settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutsText {
    Intro,
    Empty,
    LoadFailed,
    /// The `+ Add` button that opens the form.
    Add,
    PhraseLabel,
    /// The delete confirmation and its yes button.
    DeleteQuestion,
    DeleteYes,
    /// The language tabs' accessible name.
    Languages,
}

/// A fixed word or sentence of the Shortcuts settings page.
pub fn shortcuts_text(lang: Lang, k: ShortcutsText) -> &'static str {
    use ShortcutsText::*;
    let (en, fr) = match k {
        Intro => (
            "A shortcut is a phrase that stands for a sentence the assistant already understands.",
            "Un raccourci est une expression qui remplace une phrase que l'assistant comprend déjà.",
        ),
        Empty => (
            "No shortcuts yet. Teach one from a turn on the Assistant page.",
            "Aucun raccourci. Apprends-en un depuis une réponse de la page Assistant.",
        ),
        LoadFailed => (
            "The shortcuts could not be loaded.",
            "Les raccourcis n'ont pas pu être chargés.",
        ),
        Add => ("+ Add", "+ Ajouter"),
        PhraseLabel => ("Phrase", "Expression"),
        DeleteQuestion => ("Delete this shortcut?", "Supprimer ce raccourci ?"),
        DeleteYes => ("Yes, delete", "Oui, supprimer"),
        Languages => ("Language", "Langue"),
    };
    match lang {
        Lang::En => en,
        Lang::Fr => fr,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_has_both_languages() {
        use ShortcutsText::*;
        super::super::assert_table(
            &[
                Intro,
                Empty,
                LoadFailed,
                Add,
                PhraseLabel,
                DeleteQuestion,
                DeleteYes,
                Languages,
            ],
            shortcuts_text,
            &[],
        );
    }
}
