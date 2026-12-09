//! The Assistant: sentences, turns, shortcuts and wrong answers.

use axum::Json;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;

use nidoo_assist::view::{
    AssistRequest, AssistShortcut, AssistShortcuts, AssistTurn, AssistTurns, TeachShortcut,
};

use super::{Body, HttpError, HubState, get_one, optional_limit, parse_query};
use crate::assist::assist_turn_limit;

/// `POST /assist` — a sentence or the answer to a pending question; `200` with the turn,
/// `422` without text or reply, or for a question that expired.
pub(super) async fn assist(
    State(hub): HubState,
    body: Body<AssistRequest>,
) -> Result<Json<AssistTurn>, HttpError> {
    let Json(req) = body?;
    Ok(Json(hub.assist(req).await?))
}

/// `GET /assist/turns?limit=&before=` — the recent turns, newest first; `limit` is 50 by
/// default and 200 at most. `before` is a turn id: only older turns (empty = absent).
pub(super) async fn assist_turns(
    State(hub): HubState,
    RawQuery(q): RawQuery,
) -> Result<Json<AssistTurns>, HttpError> {
    let params = parse_query(q.as_deref());
    let limit = assist_turn_limit(optional_limit(&params)?);
    let before = get_one(&params, "before").filter(|id| !id.is_empty());
    Ok(Json(hub.assist_turns(limit, before).await))
}

/// `GET /assist/shortcuts` — the learned shortcuts, newest first.
pub(super) async fn assist_shortcuts(State(hub): HubState) -> Json<AssistShortcuts> {
    Json(AssistShortcuts {
        shortcuts: hub.assist_shortcuts(),
    })
}

/// `PUT /assist/shortcuts` — teaches a shortcut (`200` with it); `422` when the phrase or the
/// sentence it stands for is refused.
pub(super) async fn teach_shortcut(
    State(hub): HubState,
    body: Body<TeachShortcut>,
) -> Result<Json<AssistShortcut>, HttpError> {
    let Json(req) = body?;
    Ok(Json(hub.teach_shortcut(req).await?))
}

/// `DELETE /assist/shortcuts/{id}` — forgets a shortcut (`204`); `404` for an unknown id.
pub(super) async fn forget_shortcut(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<StatusCode, HttpError> {
    hub.forget_shortcut(&id)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /assist/turns/{id}/wrong` — marks the turn as wrongly understood (`204`); `404` for
/// an unknown id.
pub(super) async fn assist_wrong(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<StatusCode, HttpError> {
    hub.assist_mark_wrong(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}
