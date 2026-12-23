//! Which HA entities the bridge publishes.

use crate::protocol::domain_of;
use crate::registry::EntityRow;

/// The bridged domains.
pub const DOMAINS: [&str; 13] = [
    "light",
    "switch",
    "input_boolean",
    "cover",
    "climate",
    "sensor",
    "binary_sensor",
    "lock",
    "fan",
    "media_player",
    "scene",
    "button",
    "vacuum",
];

/// The include and exclude patterns of the settings: globs on the `entity_id`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    /// When not empty, only matching entities are bridged.
    pub include: Vec<String>,
    /// Matching entities are never bridged.
    pub exclude: Vec<String>,
}

impl Filter {
    /// Whether `entity_id` is bridged: a bridged domain; not disabled, hidden or from HA's MQTT
    /// integration (it would come back from the broker as a duplicate); and the patterns
    /// allow it. An entity with no registry row (a YAML one) is neither disabled nor hidden.
    pub fn bridged(&self, entity_id: &str, row: Option<&EntityRow>) -> bool {
        if !DOMAINS.contains(&domain_of(entity_id)) {
            return false;
        }
        if let Some(row) = row
            && (row.disabled_by.is_some()
                || row.hidden_by.is_some()
                || row.platform.as_deref() == Some("mqtt"))
        {
            return false;
        }
        let matches = |patterns: &[String]| patterns.iter().any(|p| glob(p.trim(), entity_id));
        (self.include.is_empty() || matches(&self.include)) && !matches(&self.exclude)
    }
}

/// Whether `text` matches `pattern`, where `*` is any run of characters and `?` one character.
pub fn glob(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0, 0);
    // The last `*` seen and the text position it is matched up to.
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}
