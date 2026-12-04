//! The five dashboard tools, in a router of their own like the ambiance tools: lists are
//! wrapped in objects, write tools go through `log_write`, and a refusal is answered in-band.

use nidoo_api::{Dashboard, DashboardView};
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};

use super::NidooMcp;
use super::params::{
    DashboardIdParams, DashboardList, Deleted, ReorderDashboardsParams, Reordered,
    SetDashboardParams,
};
use super::tools::{ToolResult, log_write};
use crate::hub::HubError;

#[tool_router(router = dashboard_tool_router, vis = "pub(super)")]
impl NidooMcp {
    /// The dashboards in display order, each with a `synthesized` flag. `house` is the
    /// generated dashboard: it can be read but not set or deleted.
    #[tool(name = "list_dashboards", annotations(read_only_hint = true))]
    async fn list_dashboards(&self) -> Json<DashboardList> {
        Json(DashboardList {
            dashboards: self.hub.dashboards(),
        })
    }

    /// One dashboard by id, with its widgets. `house` is the generated dashboard and can be
    /// read here. Fails when the id is unknown.
    #[tool(name = "get_dashboard", annotations(read_only_hint = true))]
    async fn get_dashboard(
        &self,
        Parameters(params): Parameters<DashboardIdParams>,
    ) -> ToolResult<DashboardView> {
        let view = self
            .hub
            .dashboard(&params.id)
            .ok_or(HubError::UnknownDashboard(params.id))?;
        Ok(Json(view))
    }

    /// Creates or replaces a dashboard. It takes the whole document (`id`, `name`, `order`,
    /// `widgets` and the optional `show_header`, false by default); the widget kinds are described in `docs/users/web-ui.md`. `house` is
    /// reserved and refused. Returns the saved dashboard.
    #[tool(name = "set_dashboard", annotations(idempotent_hint = true))]
    async fn set_dashboard(
        &self,
        Parameters(params): Parameters<SetDashboardParams>,
    ) -> ToolResult<Dashboard> {
        log_write("set_dashboard", &params);
        Ok(Json(self.hub.set_dashboard(params.dashboard).await?))
    }

    /// Removes a dashboard by id. `house` is the generated dashboard and cannot be deleted.
    #[tool(name = "delete_dashboard", annotations(idempotent_hint = true))]
    async fn delete_dashboard(
        &self,
        Parameters(params): Parameters<DashboardIdParams>,
    ) -> ToolResult<Deleted> {
        log_write("delete_dashboard", &params);
        self.hub.delete_dashboard(&params.id).await?;
        Ok(Json(Deleted { id: params.id }))
    }

    /// Sets the display order of the dashboards from a list of ids, first to last. The list
    /// must name every dashboard you created, exactly once; `house` is ignored and stays first.
    #[tool(name = "reorder_dashboards", annotations(idempotent_hint = true))]
    async fn reorder_dashboards(
        &self,
        Parameters(params): Parameters<ReorderDashboardsParams>,
    ) -> ToolResult<Reordered> {
        log_write("reorder_dashboards", &params);
        self.hub.reorder_dashboards(&params.order).await?;
        let order = params
            .order
            .into_iter()
            .filter(|id| id != nidoo_api::HOUSE_ID)
            .collect();
        Ok(Json(Reordered { order }))
    }
}
