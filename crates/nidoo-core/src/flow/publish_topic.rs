//! Which topics an `action.mqtt_publish` node may write. The hub publishes with its own login,
//! which the broker lets write anywhere, so a flow must not be a way around the checks on the
//! alarm, the push service or the hub's own documents.

/// The parts of the broker a flow may not publish to. The default is the hub's default
/// prefixes; the hub passes its configured ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReservedTopics {
    /// Discovery prefixes: the [`RESERVED_SUBTREES`] under them are reserved, and so are the
    /// group definitions, the group migration marker and every `…/config`.
    pub discovery: Vec<String>,
    /// Whole reserved trees (the UI documents, flows, flow labels, push).
    pub trees: Vec<String>,
    /// The alarm's prefix: its panel commands, settings and state.
    pub alarm: String,
}

impl Default for ReservedTopics {
    fn default() -> Self {
        Self {
            discovery: vec!["nidoo".into(), "homeassistant".into()],
            trees: [
                "nidoo/ui",
                "nidoo/automation",
                "nidoo/flow_labels",
                "nidoo/push",
            ]
            .map(String::from)
            .to_vec(),
            alarm: "nidoo/alarm".into(),
        }
    }
}

/// The trees under a discovery prefix that only the hub writes. `network` holds the network
/// watch definitions and `solar` the forecast cache, which the hub reads back.
const RESERVED_SUBTREES: [&str; 7] = [
    "ui",
    "automation",
    "virtual",
    "push",
    "weather",
    "solar",
    "network",
];

/// Whether `rest` (a topic without its discovery prefix) is the state of a mirrored Home
/// Assistant entity or the bridge's availability. The `…/set` command topics stay open: they
/// are how a flow drives a Home Assistant entity.
fn is_home_assistant_state(rest: &str) -> bool {
    under(rest, "ha").is_some_and(|rest| !rest.ends_with("/set"))
}

/// The longest topic MQTT can carry: its length is written on two bytes.
const MAX_TOPIC_BYTES: usize = u16::MAX as usize;

/// Whether `rest` (a topic without its discovery prefix) is a group document the hub reads back:
/// a definition or the migration marker. `group/<id>` itself takes the group's commands, so the
/// tree is not reserved as a whole.
fn is_group_document(rest: &str) -> bool {
    under(rest, "group").is_some_and(|rest| rest == "_migrated" || rest.ends_with("/definition"))
}

/// What follows `prefix/` in `topic`: empty for the prefix itself, `None` outside the tree.
fn under<'a>(topic: &'a str, prefix: &str) -> Option<&'a str> {
    let prefix = prefix.trim_end_matches('/');
    if prefix.is_empty() {
        return None;
    }
    let rest = topic.strip_prefix(prefix)?;
    if rest.is_empty() {
        Some(rest)
    } else {
        rest.strip_prefix('/')
    }
}

/// Why a flow may not publish to `topic`, or `None` when it may.
pub fn publish_topic_error(topic: &str, reserved: &ReservedTopics) -> Option<String> {
    if topic.trim().is_empty() {
        return Some("topic must not be empty".to_owned());
    }
    if topic.len() > MAX_TOPIC_BYTES {
        return Some(format!(
            "topic must not be longer than {MAX_TOPIC_BYTES} bytes"
        ));
    }
    if topic.chars().any(char::is_control) {
        return Some("topic must not hold control characters".to_owned());
    }
    if topic.contains(['+', '#']) {
        return Some("topic must not hold the wildcards `+` or `#`".to_owned());
    }
    if topic.starts_with('$') {
        return Some("topics starting with `$` belong to the broker".to_owned());
    }
    if under(topic, &reserved.alarm).is_some() {
        return Some(format!("`{topic}` belongs to the alarm"));
    }
    if reserved
        .trees
        .iter()
        .any(|tree| under(topic, tree).is_some())
    {
        return Some(format!("`{topic}` is reserved for the hub"));
    }
    for prefix in &reserved.discovery {
        let Some(rest) = under(topic, prefix) else {
            continue;
        };
        if RESERVED_SUBTREES
            .iter()
            .any(|tree| under(rest, tree).is_some())
            || is_group_document(rest)
            || is_home_assistant_state(rest)
        {
            return Some(format!("`{topic}` is reserved for the hub"));
        }
        if rest == "config" || rest.ends_with("/config") {
            return Some("a flow cannot publish discovery configs".to_owned());
        }
    }
    None
}
