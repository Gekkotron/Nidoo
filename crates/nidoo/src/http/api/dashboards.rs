//! Dashboards: the list, one dashboard and their order.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use nidoo_api::{Dashboard, DashboardReorder, DashboardView};

use crate::hub::HubError;

use super::{Body, HttpError, HubState, id_mismatch, reject_house};

/// Every valid dashboard, House first.
pub(super) async fn list_dashboards(State(hub): HubState) -> Json<Vec<DashboardView>> {
    Json(hub.dashboards())
}

/// One dashboard by id; `404` for an unknown or invalid one.
pub(super) async fn get_dashboard(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<Json<DashboardView>, HttpError> {
    hub.dashboard(&id)
        .map(Json)
        .ok_or_else(|| HttpError::from(HubError::UnknownDashboard(id)))
}

/// `403` for the reserved `house` id, `422` when the path and body ids differ or a widget
/// does not validate, `503` while the broker link is down.
pub(super) async fn put_dashboard(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<Dashboard>,
) -> Result<Json<Dashboard>, HttpError> {
    reject_house(&id)?;
    let Json(dashboard) = body?;
    if dashboard.id != id {
        return Err(id_mismatch(&id, &dashboard.id));
    }
    Ok(Json(hub.set_dashboard(dashboard).await?))
}

/// `204` once the dashboard is cleared (an invalid one too); `403` for the reserved `house` id.
pub(super) async fn delete_dashboard(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<StatusCode, HttpError> {
    reject_house(&id)?;
    hub.delete_dashboard(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `204` after reassigning orders; `422` when the list does not match the current dashboards.
pub(super) async fn reorder_dashboards(
    State(hub): HubState,
    body: Body<DashboardReorder>,
) -> Result<StatusCode, HttpError> {
    let Json(body) = body?;
    hub.reorder_dashboards(&body.order).await?;
    Ok(StatusCode::NO_CONTENT)
}
