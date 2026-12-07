//! The assistant's REST routes.

use gloo_net::http::Request;
use nidoo_api::ApiError;
use nidoo_assist::view::{
    AssistRequest, AssistShortcut, AssistShortcuts, AssistTurn, AssistTurns, TeachShortcut,
};

use super::core::{check, encode_id, read_json};

/// Sends a sentence or the answer to a pending question; the reply is the turn.
pub async fn post_assist(req: &AssistRequest) -> Result<AssistTurn, ApiError> {
    let response = check(Request::post("/api/v1/assist").json(req), None).await?;
    read_json(response).await
}

/// The recent turns, newest first, and whether the hub keeps them. With `before`, the page of
/// turns older than that turn id.
pub async fn get_turns(limit: u32, before: Option<&str>) -> Result<AssistTurns, ApiError> {
    let mut url = format!("/api/v1/assist/turns?limit={limit}");
    if let Some(id) = before {
        url.push_str(&format!("&before={}", encode_id(id)));
    }
    let response = check(Request::get(&url).build(), None).await?;
    read_json(response).await
}

/// Marks a turn as wrongly understood.
pub async fn mark_wrong(id: &str) -> Result<(), ApiError> {
    let url = format!("/api/v1/assist/turns/{}/wrong", encode_id(id));
    check(Request::post(&url).build(), None).await?;
    Ok(())
}

/// The shortcuts the assistant has learned.
pub async fn get_shortcuts() -> Result<AssistShortcuts, ApiError> {
    let response = check(Request::get("/api/v1/assist/shortcuts").build(), None).await?;
    read_json(response).await
}

/// Teaches a shortcut; a `422` comes back as an `ApiError` carrying the hub's message.
pub async fn teach(req: &TeachShortcut) -> Result<AssistShortcut, ApiError> {
    let response = check(Request::put("/api/v1/assist/shortcuts").json(req), None).await?;
    read_json(response).await
}

/// Forgets a shortcut.
pub async fn forget(id: &str) -> Result<(), ApiError> {
    let url = format!("/api/v1/assist/shortcuts/{}", encode_id(id));
    check(Request::delete(&url).build(), None).await?;
    Ok(())
}
