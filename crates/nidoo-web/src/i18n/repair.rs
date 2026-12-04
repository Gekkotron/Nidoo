//! FR/EN text: the repair page, shown while the hub's settings fail validation.

use super::*;

/// A fixed word or sentence of the repair page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepairText {
    Title,
    /// The pause line under the title.
    Lead,
    /// The button that opens a section's form.
    Fix,
    /// That button's accessible name; `{section}` is the section's name.
    FixSection,
    /// A section no form edits: the file to change by hand.
    HubFile,
    SectionAdvanced,
    SectionClimate,
    SectionLocation,
    SectionSolcast,
    SectionWeather,
    /// The JSON editor's hint above the text, for the advanced section.
    AdvancedHint,
    /// The same, for the climate section.
    ClimateHint,
    /// The JSON editor's text is not a JSON object; the reason follows.
    BadJson,
    /// The reason when the text is valid JSON but not an object.
    NotAnObject,
    /// Top-level keys the section does not have; the keys follow.
    UnknownKeys,
    /// Top-level keys the text dropped; the keys follow.
    MissingKeys,
}

/// A fixed word or sentence of the repair page.
pub fn repair_text(lang: Lang, k: RepairText) -> &'static str {
    use RepairText::*;
    let (en, fr) = match k {
        Title => (
            "Some settings are not valid",
            "Certains réglages ne sont pas valides",
        ),
        Lead => (
            "Nidoo is paused until they are fixed. Each save restarts the hub.",
            "Nidoo est en pause jusqu'à leur correction. Chaque enregistrement redémarre le hub.",
        ),
        Fix => ("Fix", "Corriger"),
        FixSection => ("Fix the {section} section", "Corriger la section {section}"),
        HubFile => (
            "No form edits this one: fix it in hub.json, then restart the hub.",
            "Aucun formulaire ne le modifie : corrigez-le dans hub.json, puis redémarrez le hub.",
        ),
        SectionAdvanced => ("Advanced", "Avancé"),
        SectionClimate => ("Climate", "Climat"),
        SectionLocation => ("Location", "Emplacement"),
        SectionSolcast => ("Solar forecast", "Prévision solaire"),
        SectionWeather => ("Weather", "Météo"),
        AdvancedHint => (
            "MQTT topics, the watchdog and the alarm, as JSON.",
            "Topics MQTT, surveillance et alarme, en JSON.",
        ),
        ClimateHint => (
            "The climate engine's switch and the topic prefix of its documents, as JSON.",
            "L'interrupteur du moteur climat et le préfixe des topics de ses documents, en JSON.",
        ),
        BadJson => (
            "This is not a valid JSON object:",
            "Ce n'est pas un objet JSON valide :",
        ),
        NotAnObject => ("expected an object", "un objet est attendu"),
        UnknownKeys => (
            "Keys this section does not have:",
            "Clés que cette section n'a pas :",
        ),
        MissingKeys => ("Keys missing from the text:", "Clés absentes du texte :"),
    };
    if lang == Lang::Fr { fr } else { en }
}

/// The text table for the current language.
pub fn use_repair_text() -> impl Fn(RepairText) -> &'static str + Copy + 'static {
    let lang = use_lang();
    move |k| repair_text(lang(), k)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Adding a variant without listing it in `ALL` fails to compile here.
    const fn listed(k: RepairText) -> bool {
        use RepairText::*;
        match k {
            Title | Lead | Fix | FixSection | HubFile | SectionAdvanced | SectionClimate
            | SectionLocation | SectionSolcast | SectionWeather | AdvancedHint | ClimateHint
            | BadJson | NotAnObject | UnknownKeys | MissingKeys => true,
        }
    }

    const ALL: &[RepairText] = {
        use RepairText::*;
        &[
            Title,
            Lead,
            Fix,
            FixSection,
            HubFile,
            SectionAdvanced,
            SectionClimate,
            SectionLocation,
            SectionSolcast,
            SectionWeather,
            AdvancedHint,
            ClimateHint,
            BadJson,
            NotAnObject,
            UnknownKeys,
            MissingKeys,
        ]
    };

    #[test]
    fn repair_copy_has_both_languages() {
        assert!(ALL.iter().all(|&k| listed(k)));
        crate::i18n::assert_table(ALL, repair_text, &[]);
    }
}
