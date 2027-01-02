//! Alerts, replies and the read-only views of entities.

use std::sync::atomic::Ordering;

use nidoo_api::{AlertView, EntityView, IgnoredView};
use nidoo_core::command::Publish;
use nidoo_core::model::Entity;
use nidoo_push::Rejected;
use tokio::sync::broadcast;

use crate::clock;

use super::{EntityDetail, Hub, HubError, Reply, StateSeen, StateTouched, WEB_INSTALL_ID};

impl Hub {
    pub(crate) fn raise_system(&self, alert: Option<serde_json::Value>) {
        if let Some(alert) = alert
            && let Err(rejected) = self.notify("system", &alert)
        {
            tracing::warn!(?rejected, "a watchdog alert was rejected");
        }
    }

    /// Raises a push alert from inside the hub (Frigate bridge, watchdogs, flows, MCP), as if
    /// `payload` arrived on `<prefix>/notification/<source>`. Returns the alert id.
    pub fn notify(&self, source: &str, payload: &serde_json::Value) -> Result<String, Rejected> {
        self.push.submit(source, payload)
    }

    /// Frigate answered `404` for `url`, fetched through the media proxy on `origin`: the event
    /// whose alert that may make pointless, if any. It is an event snapshot shown by a Frigate
    /// alert without a clip, and the bridge does not follow the event as in progress or just
    /// ended. An alert with a clip keeps it, as does every other source's.
    ///
    /// The `404` alone proves nothing: Frigate answers it for a live event whose best frame
    /// left the frame cache, and while it writes an ended event down. The caller asks Frigate
    /// for the event itself ([`MediaProxy::event_gone`]) before [`Self::remove_gone_event`].
    ///
    /// [`MediaProxy::event_gone`]: crate::media::MediaProxy::event_gone
    pub fn gone_event_candidate(&self, url: &str, origin: &str) -> Option<String> {
        let event = crate::media::snapshot_event(url)?;
        if let Some((_, bridge)) = &self.frigate
            && bridge
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .unsettled(&event, clock::now())
        {
            return None;
        }
        let id = format!("frigate-{event}");
        let shown = crate::media::proxied(url, origin);
        self.alerts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .find(&id)
            .is_some_and(|alert| {
                alert.source.as_deref() == Some("frigate")
                    && alert.video_url.is_none()
                    && alert.image_url.is_some()
                    && (alert.image_url == shown || alert.image_url.as_deref() == Some(url))
            })
            .then_some(event)
    }

    /// Frigate confirmed it no longer has the event behind snapshot `url`: its alert has
    /// nothing left to show, so it is removed from the phone and the history. The alert is
    /// checked again, as it may have gained a clip while Frigate was asked.
    pub fn remove_gone_event(&self, url: &str, origin: &str) {
        let Some(event) = self.gone_event_candidate(url, origin) else {
            return;
        };
        let id = format!("frigate-{event}");
        tracing::info!(%id, "Frigate no longer has this event; removing its alert");
        let removal = serde_json::json!({"v": 1, "id": id, "channel": "camera", "cancel": true,
            "remove": true});
        if let Err(rejected) = self.notify("frigate", &removal) {
            tracing::warn!(?rejected, "a Frigate alert removal was rejected");
        }
    }

    /// The push alerts, newest first, as the retained `<prefix>/history` holds them.
    pub fn alerts(&self) -> Vec<AlertView> {
        self.alerts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .list()
            .to_vec()
    }

    /// Publishes the reply the app would publish when the user taps `action` on alert `id`.
    pub fn reply(&self, id: &str, action: &str) -> Result<(), HubError> {
        {
            let alerts = self
                .alerts
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let alert = alerts
                .find(id)
                .ok_or_else(|| HubError::UnknownAlert(id.to_owned()))?;
            if !alert.actions.iter().any(|a| a.id == action) {
                return Err(HubError::UnknownAction(action.to_owned()));
            }
        }
        let payload = serde_json::to_string(&Reply {
            id,
            action,
            install_id: WEB_INSTALL_ID,
            ts: clock::now(),
        })
        .map_err(|err| HubError::Publish(err.to_string()))?;
        self.publish(Publish {
            topic: self.push.responses_topic(),
            payload,
            retain: false,
            qos: 1,
        })
    }

    /// Entity and device counts, for logging.
    pub fn counts(&self) -> (usize, usize) {
        let reg = self.read();
        (reg.entities().count(), reg.devices().count())
    }

    /// How many ignored discovery topics are currently logged as such (invalid payloads, not
    /// ignored components); for tests and diagnostics.
    pub fn logged_ignored_len(&self) -> usize {
        self.logged_ignored
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len()
    }

    /// The topics no entity could be made from, with the reason.
    pub fn ignored(&self) -> Vec<IgnoredView> {
        self.read()
            .ignored()
            .iter()
            .map(IgnoredView::from)
            .collect()
    }

    /// A copy of the entity, for reading its history.
    pub fn entity_for_history(&self, id: &str) -> Result<Entity, HubError> {
        self.read()
            .entity(id)
            .cloned()
            .ok_or_else(|| HubError::UnknownEntity(id.to_owned()))
    }

    pub fn entity_view(&self, id: &str) -> Option<EntityView> {
        let reg = self.read();
        let entity = reg.entity(id)?;
        let state = reg.state(id).cloned().unwrap_or_default();
        Some(EntityView::from(entity, &state))
    }

    /// The entity's view with its expanded discovery config (topics, templates, payload
    /// constants) and the override as retained, `None` when none is retained for it.
    pub fn entity_detail(&self, id: &str) -> Option<EntityDetail> {
        let reg = self.read();
        let entity = reg.entity(id)?;
        let state = reg.state(id).cloned().unwrap_or_default();
        Some(EntityDetail {
            view: EntityView::from(entity, &state),
            bindings: entity.bindings.config.clone(),
            raw_override: reg.raw_override(id).cloned(),
        })
    }

    /// How many times the broker link left `Online`.
    pub fn link_epoch(&self) -> u64 {
        self.link_epoch.load(Ordering::SeqCst)
    }

    /// A receiver of every id whose state topic was reported, changed or not. The flow engine
    /// uses it to re-seed an entity whose retained replay was identical to its last state,
    /// which the registry (it only emits real changes) does not announce.
    pub fn subscribe_state_seen(&self) -> broadcast::Receiver<StateSeen> {
        self.state_seen.subscribe()
    }

    /// A receiver of every id a state topic message arrived for, read or not (see
    /// [`StateTouched`]).
    pub fn subscribe_state_touched(&self) -> broadcast::Receiver<StateTouched> {
        self.state_touched.subscribe()
    }
}
