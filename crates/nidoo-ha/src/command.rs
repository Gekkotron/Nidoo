//! Commands on the bridge's topics as Home Assistant service calls.

use serde_json::{Map, Value};

/// One HA service call on one entity.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceCall {
    pub domain: String,
    pub service: String,
    pub entity_id: String,
    pub data: Map<String, Value>,
}
