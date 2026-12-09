//! The flow, network, dashboard and ambiance stores and their topics.

use std::sync::MutexGuard;

use crate::ambiances::AmbianceStore;
use crate::dashboards::DashboardStore;
use crate::flows::FlowStore;
use crate::network::NetworkStore;
use nidoo_api::WatchStatus;
use tokio::sync::{mpsc, watch};

use super::{EngineRequest, Hub};

impl Hub {
    /// The flow store, taken as it is when a thread panicked while holding it.
    /// The flow label catalog, taken as it is when a thread panicked while holding it.
    pub(crate) fn flow_label_slot(&self) -> MutexGuard<'_, nidoo_core::flow::FlowLabelCatalog> {
        self.flow_labels
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn flow_store(&self) -> MutexGuard<'_, FlowStore> {
        self.flow_store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The network store, taken as it is when a thread panicked while holding it.
    pub(crate) fn network_store(&self) -> MutexGuard<'_, NetworkStore> {
        self.network_store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A receiver of the network store revision.
    pub(crate) fn subscribe_network_rev(&self) -> watch::Receiver<u64> {
        self.network_rev.subscribe()
    }

    /// Records the last verdict of watch `id`.
    pub(crate) fn set_network_status(&self, id: &str, status: WatchStatus) {
        self.network_status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id.to_owned(), status);
    }

    /// Asks the flow engine to do something; nobody listening is fine (no engine started).
    pub(crate) fn send_engine(&self, request: EngineRequest) {
        let _ = self.engine_tx.send(request);
    }

    /// The topic of flow `id`.
    pub(crate) fn flow_topic(&self, id: &str) -> String {
        format!("{}/{id}", self.automation_prefix)
    }

    /// The flow id when `topic` is exactly `<automation_prefix>/<id>`; deeper topics are not flows.
    pub(super) fn flow_id_of<'a>(&self, topic: &'a str) -> Option<&'a str> {
        let id = topic
            .strip_prefix(self.automation_prefix.as_str())?
            .strip_prefix('/')?;
        (!id.is_empty() && !id.contains('/')).then_some(id)
    }

    /// The flow and node ids when `topic` is exactly `<automation_prefix>/<flow>/fired/<node>`,
    /// the retained marker of a time trigger's last fire.
    pub(super) fn fired_of<'a>(&self, topic: &'a str) -> Option<(&'a str, &'a str)> {
        let rest = topic
            .strip_prefix(self.automation_prefix.as_str())?
            .strip_prefix('/')?;
        let (flow, rest) = rest.split_once('/')?;
        let node = rest.strip_prefix("fired/")?;
        (!flow.is_empty() && !node.is_empty() && !node.contains('/')).then_some((flow, node))
    }

    pub(crate) fn dashboard_store(&self) -> MutexGuard<'_, DashboardStore> {
        self.dashboard_store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The topic of dashboard `id`.
    pub fn dashboard_topic(&self, id: &str) -> String {
        format!("{}/dashboards/{id}", self.ui_prefix)
    }

    /// The dashboard id when `topic` is exactly `<ui_prefix>/dashboards/<id>`.
    pub(super) fn dashboard_id_of<'a>(&self, topic: &'a str) -> Option<&'a str> {
        let id = topic
            .strip_prefix(self.ui_prefix.as_str())?
            .strip_prefix("/dashboards/")?;
        (!id.is_empty() && !id.contains('/')).then_some(id)
    }

    /// Applies a retained dashboard payload to the store.
    pub(crate) fn ingest_dashboard(&self, id: &str, payload: &[u8]) {
        self.dashboard_store().apply(id, payload);
    }

    pub(crate) fn ambiance_store(&self) -> MutexGuard<'_, AmbianceStore> {
        self.ambiance_store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The topic of ambiance `id`.
    pub fn ambiance_topic(&self, id: &str) -> String {
        format!("{}/ambiances/{id}", self.ui_prefix)
    }

    /// The ambiance id when `topic` is exactly `<ui_prefix>/ambiances/<id>`.
    pub(super) fn ambiance_id_of<'a>(&self, topic: &'a str) -> Option<&'a str> {
        let id = topic
            .strip_prefix(self.ui_prefix.as_str())?
            .strip_prefix("/ambiances/")?;
        (!id.is_empty() && !id.contains('/')).then_some(id)
    }

    /// The receiving end of the engine requests, handed out once.
    pub fn take_engine_requests(&self) -> Option<mpsc::UnboundedReceiver<EngineRequest>> {
        self.engine_rx
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }
}
