//! Learned shortcuts: phrases that stand for sentences the assistant already understands.
//! The list is one retained document on `<ui_prefix>/_assist_shortcuts`, intercepted by the
//! hub before the registry, like `_home`.

use std::collections::VecDeque;
use std::sync::MutexGuard;

use nidoo_api::WsEvent;
use nidoo_assist::plan::{Plan, plan_heard};
use nidoo_assist::shortcut::{MAX_LEN, MAX_SHORTCUTS, key, shortcut_id};
use nidoo_assist::view::{AssistShortcut, ShortcutsDocument, TeachShortcut};
use nidoo_core::command::Publish;
use nidoo_core::flow::Lang;

use crate::clock;
use crate::hub::{Hub, HubError};

/// How many own publishes are remembered while waiting for their echo.
const MAX_IN_FLIGHT: usize = 16;

fn tr(lang: Lang, fr: String, en: String) -> String {
    match lang {
        Lang::Fr => fr,
        Lang::En => en,
    }
}

impl Hub {
    /// The topic the document is retained on.
    pub fn shortcuts_topic(ui_prefix: &str) -> String {
        format!("{ui_prefix}/_assist_shortcuts")
    }

    fn shortcut_slot(&self) -> MutexGuard<'_, Vec<AssistShortcut>> {
        self.assist
            .shortcuts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn teach_guard(&self) -> MutexGuard<'_, VecDeque<String>> {
        self.assist
            .teach
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The learned shortcuts, newest first.
    pub fn assist_shortcuts(&self) -> Vec<AssistShortcut> {
        self.shortcut_slot().clone()
    }

    /// Learns `req`: `phrase` will stand for `means`. Teaching a phrase again replaces it and
    /// moves it first. `Rejected` for an empty or overlong text, a `means` that is the phrase
    /// itself or that the rules do not understand (shortcuts never chain), or a full list.
    pub async fn teach_shortcut(&self, req: TeachShortcut) -> Result<AssistShortcut, HubError> {
        let phrase = req.phrase.trim().to_owned();
        let means = req.means.trim().to_owned();
        let lang = req.lang;
        for (name, text) in [("phrase", &phrase), ("means", &means)] {
            if key(text).is_empty() {
                return Err(HubError::Rejected(format!("{name} is required")));
            }
            if text.chars().count() > MAX_LEN {
                return Err(HubError::Rejected(format!(
                    "{name} is too long ({MAX_LEN} characters at most)"
                )));
            }
        }
        let phrase_key = key(&phrase);
        if phrase_key == key(&means) {
            return Err(HubError::Rejected(
                "phrase and means are the same sentence".into(),
            ));
        }
        let now = clock::now();
        {
            let data = self.house_data(None);
            let house = data.house(lang, now);
            if matches!(plan_heard(&means, &house, None), Plan::NotUnderstood { .. }) {
                return Err(HubError::Rejected(tr(
                    lang,
                    format!("« {means} » : je ne comprends pas cette phrase."),
                    format!("\"{means}\": I don't understand that sentence."),
                )));
            }
        }
        let id = shortcut_id(lang, &phrase_key);
        // A std mutex: nothing below awaits, so it is never held across a suspension point.
        let mut guard = self.teach_guard();
        let mut list = self.assist_shortcuts();
        list.retain(|s| s.id != id);
        if list.len() >= MAX_SHORTCUTS {
            return Err(HubError::Rejected(tr(
                lang,
                format!("Il y a déjà {MAX_SHORTCUTS} raccourcis."),
                format!("There are already {MAX_SHORTCUTS} shortcuts."),
            )));
        }
        let shortcut = AssistShortcut {
            id,
            lang,
            phrase,
            means,
            at: now,
        };
        list.insert(0, shortcut.clone());
        self.store_shortcuts(&mut guard, list)?;
        Ok(shortcut)
    }

    /// Forgets shortcut `id`; `UnknownShortcut` when there is none.
    pub fn forget_shortcut(&self, id: &str) -> Result<(), HubError> {
        let mut guard = self.teach_guard();
        let mut list = self.assist_shortcuts();
        let before = list.len();
        list.retain(|s| s.id != id);
        if list.len() == before {
            return Err(HubError::UnknownShortcut(id.to_owned()));
        }
        self.store_shortcuts(&mut guard, list)
    }

    /// Publishes the document retained, then applies the same bytes.
    fn store_shortcuts(
        &self,
        in_flight: &mut VecDeque<String>,
        shortcuts: Vec<AssistShortcut>,
    ) -> Result<(), HubError> {
        let payload = serde_json::to_string(&ShortcutsDocument { v: 1, shortcuts })
            .map_err(|err| HubError::Rejected(format!("shortcuts: {err}")))?;
        self.publish(Publish {
            topic: Self::shortcuts_topic(&self.ui_prefix),
            payload: payload.clone(),
            retain: true,
            qos: 1,
        })?;
        in_flight.push_back(payload.clone());
        while in_flight.len() > MAX_IN_FLIGHT {
            in_flight.pop_front();
        }
        self.apply_shortcuts(payload.as_bytes());
        Ok(())
    }

    /// Applies the retained document: empty means no shortcuts, an undecodable or unknown
    /// version keeps the current list. A change is broadcast.
    ///
    /// The hub's own publishes come back from the broker, possibly after newer local changes:
    /// an echo of a document this hub published is ignored while a newer own publish still waits
    /// for its echo (the local list is newer), and drops the older ones still waiting for theirs.
    /// The echo of the last own publish is applied: a document written from outside in between
    /// (a restore) may have replaced the list, and the broker retains this one.
    pub(crate) fn ingest_shortcuts(&self, payload: &[u8]) {
        let mut in_flight = self.teach_guard();
        if let Some(at) = in_flight.iter().position(|p| p.as_bytes() == payload) {
            in_flight.drain(..=at);
            if !in_flight.is_empty() {
                return;
            }
        }
        // Under the lock, so that a teach cannot read the list between check and apply.
        self.apply_shortcuts(payload);
    }

    fn apply_shortcuts(&self, payload: &[u8]) {
        let next = if payload.is_empty() {
            Vec::new()
        } else {
            match serde_json::from_slice::<ShortcutsDocument>(payload) {
                Ok(doc) if doc.v == 1 => doc.shortcuts,
                Ok(doc) => {
                    tracing::warn!(
                        v = doc.v,
                        "ignoring a shortcuts document of an unknown version"
                    );
                    return;
                }
                Err(err) => {
                    tracing::warn!(%err, "ignoring an undecodable shortcuts document");
                    return;
                }
            }
        };
        {
            let mut slot = self.shortcut_slot();
            if *slot == next {
                return;
            }
            *slot = next;
        }
        self.broadcast(WsEvent::AssistShortcutsChanged);
    }
}
