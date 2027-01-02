//! What an entity accepts and reports, read only from what discovery recorded (`Kind`,
//! component, `Capabilities`, unit) and the type table. The editors draw these lists; they hold
//! no list of their own per device type.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::flow::Scalar;
use crate::model::{Capabilities, Command, Kind};
use crate::state::{ALARM_STATES, COVER_STATES, MEDIA_STATES, VACUUM_STATES};
use crate::types::{Shape, type_def};

/// What an entity can be told: a command template plus the inputs it takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Action {
    pub command: Command,
    pub params: Vec<Param>,
}

/// One input of an action; `key` is the field inside the command's JSON (`position`,
/// `temperature`, `value`, `brightness`, `color`, `effect`, `code`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Param {
    /// Shown value × `factor` = stored value (brightness: shown 1–100 %, stored 0–255).
    Number {
        key: String,
        min: f64,
        max: f64,
        step: f64,
        unit: Option<String>,
        factor: f64,
        optional: bool,
    },
    Choice {
        key: String,
        options: Vec<String>,
        optional: bool,
    },
    Colour {
        key: String,
    },
    /// A white temperature: the command carries mireds, people read Kelvin.
    Kelvin {
        key: String,
        min_mireds: u16,
        max_mireds: u16,
    },
    Text {
        key: String,
        secret: bool,
        optional: bool,
    },
}

impl Param {
    /// The field of the command's JSON this input writes.
    pub fn key(&self) -> &str {
        match self {
            Param::Number { key, .. }
            | Param::Choice { key, .. }
            | Param::Colour { key }
            | Param::Kelvin { key, .. }
            | Param::Text { key, .. } => key,
        }
    }
}

/// What an entity can report, as the flow engine compares it (`Scalar::of_state` /
/// `Scalar::of_generic`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reports {
    Values {
        values: Vec<Scalar>,
    },
    Number {
        unit: Option<String>,
        min: Option<f64>,
        max: Option<f64>,
    },
    Text,
    Nothing,
}

fn words<'a>(list: impl IntoIterator<Item = &'a String>) -> Reports {
    Reports::Values {
        values: list.into_iter().map(|w| Scalar::Text(w.clone())).collect(),
    }
}

fn fixed_words(list: &[&str]) -> Reports {
    Reports::Values {
        values: list.iter().map(|w| Scalar::Text((*w).to_owned())).collect(),
    }
}

fn on_off() -> Reports {
    Reports::Values {
        values: vec![Scalar::Bool(true), Scalar::Bool(false)],
    }
}

/// What an entity of `kind` (discovery `component`) can report.
pub fn reports(kind: Kind, component: &str, caps: &Capabilities, unit: Option<&str>) -> Reports {
    match kind {
        Kind::Light | Kind::Switch | Kind::BinarySensor => on_off(),
        Kind::Cover => fixed_words(COVER_STATES),
        Kind::Vacuum => fixed_words(VACUUM_STATES),
        Kind::MediaPlayer => fixed_words(MEDIA_STATES),
        Kind::Climate | Kind::WaterHeater => words(&caps.hvac_modes),
        Kind::Select => words(&caps.options),
        Kind::AlarmPanel => {
            let armed: Vec<String> = caps
                .alarm_modes
                .iter()
                // The mode's serde name (`away`, `custom_bypass`) is the state's suffix.
                .filter_map(|mode| serde_json::to_value(mode).ok())
                .filter_map(|v| v.as_str().map(|m| format!("armed_{m}")))
                .collect();
            fixed_words(
                &ALARM_STATES
                    .iter()
                    .copied()
                    .filter(|s| !s.starts_with("armed_") || armed.iter().any(|a| a == s))
                    .collect::<Vec<_>>(),
            )
        }
        Kind::Number => Reports::Number {
            unit: unit.map(str::to_owned),
            min: caps.min,
            max: caps.max,
        },
        Kind::Sensor => match unit {
            Some(unit) => Reports::Number {
                unit: Some(unit.to_owned()),
                min: None,
                max: None,
            },
            None => Reports::Text,
        },
        Kind::Generic => match type_def(component).and_then(|def| def.primary.as_deref()) {
            Some(primary) => field_reports(component, caps, unit, primary),
            None => Reports::Nothing,
        },
        Kind::Button => Reports::Nothing,
    }
}

/// What field `name` of a type-table entity reports.
pub fn field_reports(
    component: &str,
    caps: &Capabilities,
    unit: Option<&str>,
    name: &str,
) -> Reports {
    let Some(field) = type_def(component).and_then(|def| def.fields.get(name)) else {
        return Reports::Nothing;
    };
    let generic = caps.generic.as_ref();
    match field.shape {
        Shape::OnOff => on_off(),
        Shape::Choice => match generic.and_then(|g| g.options.get(name)) {
            Some(options) => words(options),
            None => words(field.values.iter().map(|w| &w.value)),
        },
        Shape::Number => {
            let range = generic.and_then(|g| g.ranges.get(name));
            Reports::Number {
                unit: unit.map(str::to_owned),
                min: range.map(|r| r.min),
                max: range.map(|r| r.max),
            }
        }
        Shape::Text => Reports::Text,
        Shape::Picture | Shape::Version => Reports::Nothing,
    }
}

/// Light colour modes the colour input can drive.
const COLOUR_MODES: &[&str] = &["hs", "xy", "rgb", "rgbw", "rgbww"];

fn bare(command: Command) -> Action {
    Action {
        command,
        params: Vec::new(),
    }
}

fn number(key: &str, min: f64, max: f64, step: f64, unit: Option<&str>) -> Param {
    Param::Number {
        key: key.to_owned(),
        min,
        max,
        step,
        unit: unit.map(str::to_owned),
        factor: 1.0,
        optional: false,
    }
}

fn code(required: bool) -> Vec<Param> {
    if required {
        vec![Param::Text {
            key: "code".to_owned(),
            secret: true,
            optional: false,
        }]
    } else {
        Vec::new()
    }
}

/// The commands an entity of `kind` (discovery `component`) accepts, in the order the editors
/// offer them.
pub fn actions(kind: Kind, component: &str, caps: &Capabilities) -> Vec<Action> {
    match kind {
        Kind::Light => {
            let mut on = bare(Command::TurnOn {
                brightness: None,
                color: None,
                effect: None,
                color_temp: None,
            });
            if caps.brightness {
                on.params.push(Param::Number {
                    key: "brightness".to_owned(),
                    min: 1.0,
                    max: 100.0,
                    step: 1.0,
                    unit: Some("%".to_owned()),
                    factor: 2.55,
                    optional: true,
                });
            }
            if let (Some(min_mireds), Some(max_mireds)) = (caps.min_mireds, caps.max_mireds) {
                on.params.push(Param::Kelvin {
                    key: "color_temp".to_owned(),
                    min_mireds,
                    max_mireds,
                });
            }
            if caps
                .color_modes
                .iter()
                .any(|m| COLOUR_MODES.contains(&m.as_str()))
            {
                on.params.push(Param::Colour {
                    key: "color".to_owned(),
                });
            }
            if !caps.effects.is_empty() {
                on.params.push(Param::Choice {
                    key: "effect".to_owned(),
                    options: caps.effects.clone(),
                    optional: true,
                });
            }
            vec![on, bare(Command::TurnOff), bare(Command::Toggle)]
        }
        Kind::Switch => vec![
            bare(Command::TurnOn {
                brightness: None,
                color: None,
                effect: None,
                color_temp: None,
            }),
            bare(Command::TurnOff),
            bare(Command::Toggle),
        ],
        Kind::Cover => {
            let mut list = Vec::new();
            if caps.open_close {
                list.extend([bare(Command::Open), bare(Command::Close)]);
            }
            if caps.stop {
                list.push(bare(Command::Stop));
            }
            if caps.position {
                list.push(Action {
                    command: Command::SetPosition { position: 0 },
                    params: vec![number("position", 0.0, 100.0, 1.0, Some("%"))],
                });
            }
            list
        }
        Kind::Climate | Kind::WaterHeater => {
            let (min, max) = (caps.min_temp.unwrap_or(5.0), caps.max_temp.unwrap_or(35.0));
            let step = caps.temp_step.unwrap_or(0.5);
            // A new action starts mid-range, on a step, rather than at the coldest setting.
            let start = (min + ((max - min) / 2.0 / step).round() * step).clamp(min, max);
            let mut list = vec![Action {
                command: Command::SetTemperature { temperature: start },
                params: vec![number("temperature", min, max, step, Some("°C"))],
            }];
            list.extend(
                caps.hvac_modes
                    .iter()
                    .map(|mode| bare(Command::SetHvacMode { mode: mode.clone() })),
            );
            list.extend(
                caps.fan_modes
                    .iter()
                    .map(|mode| bare(Command::SetFanMode { mode: mode.clone() })),
            );
            list.extend(caps.preset_modes.iter().map(|preset| {
                bare(Command::SetPreset {
                    preset: preset.clone(),
                })
            }));
            list
        }
        Kind::Number => {
            let min = caps.min.unwrap_or(0.0);
            vec![Action {
                command: Command::SetNumber { value: min },
                params: vec![number(
                    "value",
                    min,
                    caps.max.unwrap_or(100.0),
                    caps.step.unwrap_or(1.0),
                    None,
                )],
            }]
        }
        Kind::Select => caps
            .options
            .iter()
            .map(|option| {
                bare(Command::SelectOption {
                    option: option.clone(),
                })
            })
            .collect(),
        Kind::Button => vec![bare(Command::Press)],
        Kind::AlarmPanel => {
            let mut list = vec![Action {
                command: Command::Disarm { code: None },
                params: code(caps.code_disarm_required),
            }];
            list.extend(caps.alarm_modes.iter().map(|mode| Action {
                command: Command::Arm {
                    mode: *mode,
                    code: None,
                },
                params: code(caps.code_arm_required),
            }));
            list
        }
        Kind::Vacuum => caps
            .vacuum_actions
            .iter()
            .map(|action| {
                bare(Command::VacuumAction {
                    action: action.clone(),
                })
            })
            .chain(caps.fan_speeds.iter().map(|speed| {
                bare(Command::SetFanSpeed {
                    speed: speed.clone(),
                })
            }))
            .collect(),
        Kind::Generic => generic(component, caps),
        Kind::MediaPlayer => caps
            .media_features
            .iter()
            .map(|feature| match feature.as_str() {
                "play_media" => Action {
                    command: Command::PlayMedia {
                        query: String::new(),
                    },
                    params: vec![Param::Text {
                        key: "query".to_owned(),
                        secret: false,
                        optional: false,
                    }],
                },
                "play_playlist" => bare(Command::PlayPlaylist {
                    playlist: "favorites".to_owned(),
                    shuffle: true,
                    source: None,
                    fade_in_s: 60,
                }),
                action => bare(Command::MediaAction {
                    action: action.to_owned(),
                }),
            })
            .collect(),
        Kind::Sensor | Kind::BinarySensor => Vec::new(),
    }
}

/// One action per announced control of a type-table entity: two for an on/off control, one
/// per option for a choice, one with an input for a number or a text.
fn generic(component: &str, caps: &Capabilities) -> Vec<Action> {
    let (Some(def), Some(generic)) = (type_def(component), caps.generic.as_ref()) else {
        return Vec::new();
    };
    let control = |name: &str, value: Option<Value>| Command::Control {
        control: name.to_owned(),
        value,
    };
    let mut list = Vec::new();
    for name in &generic.controls {
        let Some(ctl) = def.controls.get(name) else {
            continue;
        };
        if ctl.press {
            list.push(bare(control(name, None)));
            continue;
        }
        let field = ctl.field.as_deref().unwrap_or(name.as_str());
        match ctl.shape {
            Shape::OnOff => {
                list.extend([true, false].map(|on| bare(control(name, Some(Value::Bool(on))))))
            }
            Shape::Choice => list.extend(
                generic
                    .options
                    .get(field)
                    .into_iter()
                    .flatten()
                    .map(|option| bare(control(name, Some(Value::String(option.clone()))))),
            ),
            Shape::Number => {
                let range = generic.ranges.get(field);
                let min = range.map_or(0.0, |r| r.min);
                list.push(Action {
                    command: control(name, Some(serde_json::json!(min))),
                    params: vec![number(
                        "value",
                        min,
                        range.map_or(100.0, |r| r.max),
                        range.map_or(1.0, |r| r.step),
                        None,
                    )],
                });
            }
            Shape::Text => list.push(Action {
                command: control(name, Some(Value::String(String::new()))),
                params: vec![Param::Text {
                    key: "value".to_owned(),
                    secret: generic.secret,
                    optional: false,
                }],
            }),
            Shape::Picture | Shape::Version => {}
        }
    }
    list
}

#[cfg(test)]
mod tests;
