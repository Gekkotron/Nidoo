//! Learned shortcuts: phrases that stand for sentences the assistant already understands.
//! The list is one retained document on `<ui_prefix>/_assist_shortcuts`, intercepted by the
//! hub before the registry, like `_home`.

use std::sync::MutexGuard;

use nidoo_api::WsEvent;
use nidoo_assist::plan::{Plan, plan_heard};
use nidoo_assist::shortcut::{MAX_LEN, MAX_SHORTCUTS, key, shortcut_id};
use nidoo_assist::view::{AssistShortcut, ShortcutsDocument, TeachShortcut};
use nidoo_core::command::Publish;
use nidoo_core::flow::Lang;

use crate::clock;
use crate::hub::{Hub, HubError};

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

    fn teach_guard(&self) -> MutexGuard<'_, ()> {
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
        let _guard = self.teach_guard();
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
        self.store_shortcuts(list)?;
        Ok(shortcut)
    }

    /// Forgets shortcut `id`; `UnknownShortcut` when there is none.
    pub fn forget_shortcut(&self, id: &str) -> Result<(), HubError> {
        let _guard = self.teach_guard();
        let mut list = self.assist_shortcuts();
        let before = list.len();
        list.retain(|s| s.id != id);
        if list.len() == before {
            return Err(HubError::UnknownShortcut(id.to_owned()));
        }
        self.store_shortcuts(list)
    }

    /// Publishes the document retained, then applies the same bytes.
    fn store_shortcuts(&self, shortcuts: Vec<AssistShortcut>) -> Result<(), HubError> {
        let payload = serde_json::to_string(&ShortcutsDocument { v: 1, shortcuts })
            .map_err(|err| HubError::Rejected(format!("shortcuts: {err}")))?;
        self.publish(Publish {
            topic: Self::shortcuts_topic(&self.ui_prefix),
            payload: payload.clone(),
            retain: true,
        })?;
        self.ingest_shortcuts(payload.as_bytes());
        Ok(())
    }

    /// Applies the retained document: empty means no shortcuts, an undecodable or unknown
    /// version keeps the current list. A change is broadcast.
    pub(crate) fn ingest_shortcuts(&self, payload: &[u8]) {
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
