//! The wire types of the assistant: what the web sends, the turns the hub returns and logs.

use nidoo_core::flow::Lang;
use serde::{Deserialize, Serialize};

/// How a sentence was understood, for the "how it understood" panel and the log.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct Trace {
    /// The normalised words.
    pub words: Vec<String>,
    pub intent: Option<String>,
    /// The area id.
    pub room: Option<String>,
    /// How the room was found ("mots : chambre, lea", "choix").
    pub room_how: Option<String>,
    pub entities: Vec<String>,
    /// The value and its arithmetic ("19 − 0,5 = 18,5 °C").
    pub value: Option<String>,
    /// The safety check and its result.
    pub gate: Option<String>,
    pub actions: Vec<ActionTrace>,
    pub elapsed_us: u64,
    /// The language the sentence was read in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
    /// The sentence was an answer to the pending question (tapped or typed), not a new sentence.
    pub tapped: bool,
    /// The learned shortcut that rewrote the sentence, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<ShortcutTrace>,
}

/// A learned shortcut that stood in for the typed phrase.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct ShortcutTrace {
    pub phrase: String,
    pub means: String,
}

/// A phrase that stands for a sentence the assistant already understands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct AssistShortcut {
    pub id: String,
    pub lang: Lang,
    pub phrase: String,
    pub means: String,
    /// Unix seconds when it was taught.
    pub at: u64,
}

/// The stored shortcuts file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct ShortcutsDocument {
    /// Format version, 1.
    pub v: u32,
    pub shortcuts: Vec<AssistShortcut>,
}

/// Body of the list endpoint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct AssistShortcuts {
    pub shortcuts: Vec<AssistShortcut>,
}

/// Body of the teach endpoint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct TeachShortcut {
    pub lang: Lang,
    pub phrase: String,
    pub means: String,
}

/// One action and what happened to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct ActionTrace {
    pub target: String,
    pub what: String,
    /// `ok`, `skipped` or `failed: <reason>`; prefixed `simulated` in Simulation.
    pub result: String,
}

/// `POST /api/v1/assist`: a sentence, or the answer to a pending question.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct AssistRequest {
    /// The id the page generated once for this browser; one pending question per client.
    pub client: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub reply: Option<PendingReply>,
    /// Plan and reply, but send nothing to the house.
    #[serde(default)]
    pub simulate: bool,
    /// The language of the screen: `fr` (the default) or `en`. A sentence is read, and
    /// answered, in the language it is written in; in this one when it could be either.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<Lang>,
}

impl AssistRequest {
    /// The language of this request: French unless `en` is asked.
    pub fn lang(&self) -> Lang {
        self.lang.unwrap_or(Lang::Fr)
    }
}

/// A tapped answer to a pending question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub enum PendingReply {
    Choice { pending: String, choice: usize },
    Yes { pending: String },
    No { pending: String },
}

/// The question a turn leaves pending.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct Question {
    pub pending: String,
    pub kind: QuestionKind,
    /// The labels of the choices; empty for a confirmation (Oui / Non).
    pub choices: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub enum QuestionKind {
    Choice,
    Confirm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub enum OutcomeKind {
    Acted,
    Answered,
    Asked,
    Confirming,
    NotUnderstood,
    Failed,
}

impl OutcomeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OutcomeKind::Acted => "acted",
            OutcomeKind::Answered => "answered",
            OutcomeKind::Asked => "asked",
            OutcomeKind::Confirming => "confirming",
            OutcomeKind::NotUnderstood => "not_understood",
            OutcomeKind::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [
            OutcomeKind::Acted,
            OutcomeKind::Answered,
            OutcomeKind::Asked,
            OutcomeKind::Confirming,
            OutcomeKind::NotUnderstood,
            OutcomeKind::Failed,
        ]
        .into_iter()
        .find(|k| k.as_str() == s)
    }
}

/// One exchange: what was typed or tapped, the reply, and how it was understood.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct AssistTurn {
    pub id: String,
    /// Unix seconds.
    pub at: u64,
    pub client: String,
    /// The sentence, or the tapped answer ("Oui", a choice's label).
    pub text: String,
    pub simulate: bool,
    pub outcome: OutcomeKind,
    pub reply: String,
    pub question: Option<Question>,
    pub trace: Trace,
    /// Marked "wrongly understood" with the Faux button.
    pub wrong: bool,
}

/// `GET /api/v1/assist/turns`: newest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct AssistTurns {
    pub turns: Vec<AssistTurn>,
    /// The history database keeps turns; false = only the hub's memory (lost on restart).
    pub kept: bool,
    /// Older turns exist beyond this page.
    #[serde(default)]
    pub more: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_trace_json_still_reads() {
        let t = serde_json::from_str::<Trace>(
            r#"{"words":["a"],"intent":null,"room":null,"roomHow":null,"entities":[],"value":null,"gate":null,"actions":[],"elapsedUs":3}"#,
        )
        .unwrap();
        assert_eq!(t.lang, None);
        assert!(!t.tapped);
        assert_eq!(t.shortcut, None);
    }
}
