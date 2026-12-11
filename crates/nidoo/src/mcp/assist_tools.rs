//! The three assistant and schedule tools, in a router of their own combined in
//! [`NidooMcp::new`].

use nidoo_api::SchedulePreview;
use nidoo_assist::view::AssistTurns;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};

use super::params::{AssistTurnsParams, MarkedWrong, PreviewScheduleParams, TurnIdParams};
use super::tools::{ToolResult, log_write};
use super::{NidooMcp, ToolError};
use crate::assist::assist_turn_limit;

#[tool_router(router = assist_tool_router, vis = "pub(super)")]
impl NidooMcp {
    /// The recent assistant turns, newest first. `limit` is 50 by default and 200 at most.
    /// `more` says older turns exist: page back with `before` set to the oldest id shown.
    /// `kept: false` means only the hub's memory holds them (lost on restart).
    #[tool(name = "list_assist_turns", annotations(read_only_hint = true))]
    async fn list_assist_turns(
        &self,
        Parameters(params): Parameters<AssistTurnsParams>,
    ) -> Json<AssistTurns> {
        let before = params.before.as_deref().filter(|id| !id.is_empty());
        Json(
            self.hub
                .assist_turns(assist_turn_limit(params.limit), before)
                .await,
        )
    }

    /// Marks an assistant turn as wrongly understood. Fails when the id is unknown.
    #[tool(name = "mark_assist_wrong", annotations(idempotent_hint = true))]
    async fn mark_assist_wrong(
        &self,
        Parameters(params): Parameters<TurnIdParams>,
    ) -> ToolResult<MarkedWrong> {
        log_write("mark_assist_wrong", &params);
        self.hub.assist_mark_wrong(&params.id).await?;
        Ok(Json(MarkedWrong { id: params.id }))
    }

    /// The next ticks of a 5-field cron expression read in the house time zone, for checking
    /// a `trigger.schedule` card while writing a flow. `count` is 3 by default, 1 to 10.
    #[tool(name = "preview_schedule", annotations(read_only_hint = true))]
    async fn preview_schedule(
        &self,
        Parameters(params): Parameters<PreviewScheduleParams>,
    ) -> ToolResult<SchedulePreview> {
        let preview = crate::flows::schedule::preview_schedule(
            self.hub.zone(),
            &params.cron,
            params.count,
            chrono::Utc::now(),
        )
        .map_err(|err| ToolError(format!("bad_request: {err}")))?;
        Ok(Json(preview))
    }
}
