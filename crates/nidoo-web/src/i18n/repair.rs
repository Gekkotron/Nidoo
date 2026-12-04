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
    /// A section no form edits: the file to change by hand.
    HubFile,
    SectionAdvanced,
    SectionClimate,
    SectionLocation,
    SectionSolcast,
    SectionWeather,
    /// The advanced editor's hint above the text.
    AdvancedHint,
    /// The advanced editor's text is not a JSON object; the parser's reason follows.
    BadJson,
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
        BadJson => (
            "This is not a valid JSON object:",
            "Ce n'est pas un objet JSON valide :",
        ),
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
            Title | Lead | Fix | HubFile | SectionAdvanced | SectionClimate | SectionLocation
            | SectionSolcast | SectionWeather | AdvancedHint | BadJson => true,
        }
    }

    const ALL: &[RepairText] = {
        use RepairText::*;
        &[
            Title,
            Lead,
            Fix,
            HubFile,
            SectionAdvanced,
            SectionClimate,
            SectionLocation,
            SectionSolcast,
            SectionWeather,
            AdvancedHint,
            BadJson,
        ]
    };

    #[test]
    fn repair_copy_has_both_languages() {
        assert!(ALL.iter().all(|&k| listed(k)));
        crate::i18n::assert_table(ALL, repair_text, &[]);
    }
}
