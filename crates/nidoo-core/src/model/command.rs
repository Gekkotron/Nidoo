//! Commands a client can send to an entity, as the app's `Command`.

use serde::{Deserialize, Serialize};

/// A light colour without brightness: `h` in degrees 0..<360, `s` in percent 0..=100.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct Hs {
    pub h: f64,
    pub s: f64,
}

/// Alarm panel arming modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AlarmMode {
    Home,
    Away,
    Night,
    Vacation,
    CustomBypass,
}

/// What a client asks an entity to do; the hub maps it to MQTT publishes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// `brightness` is 0..=255; `color` carries no brightness; `effect` is one of the light's
    /// effects; `color_temp` is in mireds, within the light's range, and excludes `color`.
    TurnOn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        brightness: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<Hs>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color_temp: Option<u16>,
    },
    TurnOff,
    Toggle,
    /// `position` is 0 (closed) ..= 100 (open).
    SetPosition {
        position: u8,
    },
    Open,
    Close,
    Stop,
    /// Tilts a cover's slats; `percent` is 0 ..= 100 of the device's tilt range.
    SetTilt {
        percent: u8,
    },
    /// Sends the cover's `tilt_opened_value`.
    OpenTilt,
    /// Sends the cover's `tilt_closed_value`.
    CloseTilt,
    SetTemperature {
        temperature: f64,
    },
    SetHvacMode {
        mode: String,
    },
    SetFanMode {
        mode: String,
    },
    /// One of a climate's `preset_modes`.
    SetPreset {
        preset: String,
    },
    SetNumber {
        value: f64,
    },
    SelectOption {
        option: String,
    },
    Press,
    Arm {
        mode: AlarmMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
    },
    Disarm {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
    },
    /// `action` is one of start, pause, stop, return_to_base, locate.
    VacuumAction {
        action: String,
    },
    SetFanSpeed {
        speed: String,
    },
    /// A media player's `play`, `pause`, `next` or `previous`. `play` on an idle player means
    /// "play something".
    MediaAction {
        action: String,
    },
    /// Plays what the words name, as heard (the player searches).
    PlayMedia {
        query: String,
    },
    /// Plays a playlist (`favorites` or a player playlist id), optionally on another output
    /// (an id from the player's `source_list`), fading in over `fade_in_s` seconds.
    PlayPlaylist {
        playlist: String,
        #[serde(default = "default_true")]
        shuffle: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
        #[serde(default)]
        fade_in_s: u32,
    },
    /// A control a generic entity announces (`capabilities.generic.controls`); `value` follows
    /// the control's shape: absent for a press, a bool, a number or a string.
    Control {
        control: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<serde_json::Value>,
    },
}

impl Command {
    /// Whether sending the command a second time leaves the entity as one send would: it
    /// names the state it wants (on, off, a position, a value). A toggle, a press, a cover's
    /// stop, an alarm change, a vacuum or media action and a generic control do not, so a
    /// copy of one that already landed could undo or repeat it.
    pub fn safe_to_resend(&self) -> bool {
        match self {
            Self::TurnOn { .. }
            | Self::TurnOff
            | Self::SetPosition { .. }
            | Self::Open
            | Self::Close
            | Self::SetTilt { .. }
            | Self::OpenTilt
            | Self::CloseTilt
            | Self::SetTemperature { .. }
            | Self::SetHvacMode { .. }
            | Self::SetFanMode { .. }
            | Self::SetPreset { .. }
            | Self::SetNumber { .. }
            | Self::SelectOption { .. }
            | Self::SetFanSpeed { .. } => true,
            Self::Toggle
            | Self::Stop
            | Self::Press
            | Self::Arm { .. }
            | Self::Disarm { .. }
            | Self::VacuumAction { .. }
            | Self::MediaAction { .. }
            | Self::PlayMedia { .. }
            | Self::PlayPlaylist { .. }
            | Self::Control { .. } => false,
        }
    }
}

fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_commands_that_name_a_state_are_safe_to_resend() {
        let safe = [
            Command::TurnOn {
                brightness: Some(255),
                color: None,
                effect: None,
                color_temp: None,
            },
            Command::TurnOff,
            Command::SetPosition { position: 40 },
            Command::Open,
            Command::Close,
            Command::SetNumber { value: 3.0 },
            Command::SelectOption {
                option: "eco".to_owned(),
            },
        ];
        for command in &safe {
            assert!(command.safe_to_resend(), "{command:?}");
        }
        let unsafe_ = [
            Command::Toggle,
            Command::Stop,
            Command::Press,
            Command::Disarm { code: None },
            Command::MediaAction {
                action: "next".to_owned(),
            },
            Command::Control {
                control: "beep".to_owned(),
                value: None,
            },
        ];
        for command in &unsafe_ {
            assert!(!command.safe_to_resend(), "{command:?}");
        }
    }
}
