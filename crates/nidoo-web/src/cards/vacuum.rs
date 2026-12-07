//! The vacuum card: the activity with the battery level, one primary start / pause button, an
//! icon button per other supported action and a fan speed select. The sheet adds the buttons
//! of the vacuum's device (a bridge's room buttons) and its map, a picture entity folded into it.

use leptos::prelude::*;
use nidoo_api::EntityView;
use nidoo_core::model::{Command, EntityCategory, EntityState, Kind, StateValue, VacuumState};

use super::text::{vacuum_caption, vacuum_sentence};
use super::{ModeSelect, Sender};
use crate::components::card_frame::{CardFrame, open_entity};
use crate::components::card_place::{CardPlace, use_card_place};
use crate::format::word;
use crate::house::House;
use crate::i18n::devices::{DeviceText, device_text};
use crate::i18n::{Key, Lang, text, use_lang, use_text};
use crate::icons::vacuum_action_icon;
use crate::live_icon::view::LivePicture;

/// The short button label for a vacuum action.
pub(crate) fn action_label(lang: Lang, action: &str) -> String {
    match action {
        "return_to_base" => device_text(lang, DeviceText::Dock).into(),
        "clean_spot" => device_text(lang, DeviceText::Spot).into(),
        "locate" => device_text(lang, DeviceText::Locate).into(),
        "stop" => device_text(lang, DeviceText::Stop).into(),
        "start" => text(lang, Key::Start).into(),
        "pause" => text(lang, Key::Pause).into(),
        other => word(other),
    }
}

/// The primary action for the current activity and its label: pause while cleaning, resume
/// when paused, start otherwise. `None` when the vacuum supports neither.
fn primary_action(
    lang: Lang,
    activity: Option<&str>,
    actions: &[String],
) -> Option<(&'static str, String)> {
    let has = |a: &str| actions.iter().any(|x| x == a);
    let (action, key) = match activity {
        Some("cleaning") if has("pause") => ("pause", Key::Pause),
        Some("paused") if has("start") => ("start", Key::Resume),
        _ if has("start") => ("start", Key::Start),
        _ => return None,
    };
    Some((action, text(lang, key).to_owned()))
}

/// How often an open sheet reloads the map while the vacuum moves.
const MAP_REFRESH: std::time::Duration = std::time::Duration::from_secs(5);

/// A button's own name: "Clean kitchen" rather than the display name "Roborock Clean kitchen",
/// unless the user renamed it.
pub(crate) fn button_label(button: &EntityView) -> String {
    let renamed = button
        .ui
        .name
        .as_deref()
        .is_some_and(|n| !n.trim().is_empty());
    match &button.label {
        Some(label) if !renamed && !label.trim().is_empty() => label.clone(),
        _ => button.name.clone(),
    }
}

/// The buttons the vacuum's sheet offers: the shown buttons of its device, by label.
pub(crate) fn device_buttons<'a>(
    vacuum: &EntityView,
    entities: impl IntoIterator<Item = &'a EntityView>,
) -> Vec<EntityView> {
    let Some(device) = vacuum.device_id.as_deref() else {
        return Vec::new();
    };
    let mut buttons: Vec<EntityView> = entities
        .into_iter()
        .filter(|e| {
            e.kind == Kind::Button
                && e.device_id.as_deref() == Some(device)
                && e.category == EntityCategory::Primary
                && e.enabled_by_default
                && !e.ui.hidden
                && e.part_of.is_none()
        })
        .cloned()
        .collect();
    buttons.sort_by_cached_key(|b| (button_label(b).to_lowercase(), b.id.clone()));
    buttons
}

/// The id of the vacuum's map: the first picture entity folded into it.
pub(crate) fn map_of<'a>(
    vacuum_id: &str,
    entities: impl IntoIterator<Item = &'a EntityView>,
) -> Option<String> {
    entities
        .into_iter()
        .find(|e| {
            e.part_of.as_deref() == Some(vacuum_id)
                && matches!(e.component.as_str(), "image" | "camera")
        })
        .map(|e| e.id.clone())
}

/// Whether the map changes while the sheet is open: the vacuum is on its way somewhere.
pub(crate) fn map_moves(activity: Option<&str>) -> bool {
    matches!(activity, Some("cleaning" | "returning"))
}

/// The picture URL of map `id` at version `v`.
fn map_src(id: &str, v: u64) -> String {
    format!(
        "/api/v1/entities/{}/picture?v={v}",
        crate::api::encode_id(id)
    )
}

/// The device's buttons, one press each.
#[component]
fn DeviceButtons(buttons: Vec<EntityView>, sender: Sender) -> impl IntoView {
    let row = buttons
        .into_iter()
        .map(|b| {
            let id = b.id.clone();
            let text = button_label(&b);
            view! {
                <button
                    type="button"
                    class="btn vacuum__device-button"
                    on:click=move |_| sender.send(&id, Command::Press, None)
                >
                    {text}
                </button>
            }
        })
        .collect_view();
    view! { <div class="vacuum__device-buttons">{row}</div> }
}

/// The map picture, reloaded every [`MAP_REFRESH`] while `moving`, hidden when it fails.
#[component]
fn VacuumMap(id: String, moving: bool) -> impl IntoView {
    let version = RwSignal::new(crate::energy::now_ms());
    #[cfg(target_arch = "wasm32")]
    if moving
        && let Ok(handle) = set_interval_with_handle(
            move || {
                version.try_set(crate::energy::now_ms());
            },
            MAP_REFRESH,
        )
    {
        on_cleanup(move || handle.clear());
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (moving, MAP_REFRESH);
    let broken = RwSignal::new(false);
    let t = crate::i18n::devices::use_device_text();
    move || {
        (!broken.get()).then(|| {
            view! {
                <img
                    class="vacuum__map"
                    src=map_src(&id, version.get())
                    alt=move || t(DeviceText::Map)
                    on:error=move |_| broken.set(true)
                />
            }
        })
    }
}

#[component]
pub fn VacuumCard(entity: EntityView) -> impl IntoView {
    let sender = Sender::from_context();
    let lang = use_lang();
    let t = use_text();
    let td = crate::i18n::devices::use_device_text();
    let in_sheet = use_card_place() == CardPlace::Sheet;
    let label = super::live_value(&entity);
    let (activity, battery, fan) = match &entity.state.value {
        StateValue::Vacuum(v) => (v.state.clone(), v.battery, v.fan_speed.clone()),
        _ => (None, None, None),
    };
    let actions = entity.capabilities.vacuum_actions.clone();
    let caption_fan = fan.clone();

    let battery_view = battery.map(|level| {
        let fill = format!("width: {}%", level.min(100));
        view! {
            <span class="vacuum__battery" class:vacuum__battery--low=level < 20 title=move || t(Key::Battery)>
                <span class="vacuum__battery-glyph" aria-hidden="true">
                    <span class="vacuum__battery-fill" style=fill></span>
                </span>
                {format!("{level}\u{a0}%")}
            </span>
        }
    });

    let primary_view =
        primary_action(Lang::En, activity.as_deref(), &actions).map(|(action, _)| {
            let id = entity.id.clone();
            let (actions, activity) = (actions.clone(), activity.clone());
            let text = move || {
                primary_action(lang(), activity.as_deref(), &actions)
                    .map(|(_, text)| text)
                    .unwrap_or_default()
            };
            view! {
                <button
                    type="button"
                    class="btn vacuum__primary"
                    class:vacuum__primary--pause=action == "pause"
                    on:click=move |_| {
                        sender.send(&id, Command::VacuumAction { action: action.into() }, None);
                    }
                >
                    <span class="vacuum__primary-icon" inner_html=vacuum_action_icon(action)></span>
                    {text}
                </button>
            }
        });
    let home_view = actions.iter().any(|a| a == "return_to_base").then(|| {
        let id = entity.id.clone();
        view! {
            <button
                type="button"
                class="btn btn--round vacuum__home"
                aria-label=move || t(Key::SendHome)
                inner_html=vacuum_action_icon("return_to_base")
                on:click=move |_| {
                    let action = "return_to_base".to_owned();
                    sender.send(&id, Command::VacuumAction { action }, None);
                }
            ></button>
        }
    });

    // The other actions and the fan speed are one tap away, in the sheet.
    let secondary = in_sheet.then(|| {
        actions
            .iter()
            .filter(|a| !matches!(a.as_str(), "start" | "pause" | "return_to_base"))
            .cloned()
            .map(|action| {
                let id = entity.id.clone();
                let name = action.clone();
                let text = move || action_label(lang(), &name);
                let icon = vacuum_action_icon(&action);
                view! {
                    <button
                        type="button"
                        class="btn btn--icon"
                        aria-label=text.clone()
                        title=text
                        inner_html=icon
                        on:click=move |_| {
                            sender.send(&id, Command::VacuumAction { action: action.clone() }, None);
                        }
                    ></button>
                }
            })
            .collect_view()
    });
    let fan_select = (in_sheet && !entity.capabilities.fan_speeds.is_empty()).then(|| {
        let id = entity.id.clone();
        let state = entity.state.clone();
        let on_select = Callback::new(move |speed: String| {
            let guess = match &state.value {
                StateValue::Vacuum(v) => Some(EntityState {
                    value: StateValue::Vacuum(VacuumState {
                        fan_speed: Some(speed.clone()),
                        ..v.clone()
                    }),
                    ..state.clone()
                }),
                _ => None,
            };
            sender.send(&id, Command::SetFanSpeed { speed }, guess);
        });
        let options = entity.capabilities.fan_speeds.clone();
        view! {
            <ModeSelect label=Signal::derive(move || td(DeviceText::FanSpeed).to_owned()) options=options selected=fan on_select=on_select captioned=true />
        }
    });

    // The device's buttons and its map: what a bridge publishes beside the vacuum.
    let (buttons_view, map_view) = if in_sheet {
        let house = use_context::<House>();
        let (buttons, map) = house.map_or_else(
            || (Vec::new(), None),
            |house| {
                house.entities.with_untracked(|m| {
                    (
                        device_buttons(&entity, m.values()),
                        map_of(&entity.id, m.values()),
                    )
                })
            },
        );
        let moving = map_moves(activity.as_deref());
        (
            (!buttons.is_empty())
                .then(|| view! { <DeviceButtons buttons=buttons sender=sender /> }),
            map.map(|id| view! { <VacuumMap id=id moving=moving /> }),
        )
    } else {
        (None, None)
    };

    let sentence_activity = activity.clone();
    let sentence = move || {
        vacuum_sentence(lang(), sentence_activity.as_deref())
            .map(|s| view! { <p class="vacuum__sentence">{s}</p> })
    };
    // Without a sentence the state line says what the hub said.
    let state_line = vacuum_sentence(Lang::En, activity.as_deref())
        .is_none()
        .then_some(label);
    let caption_activity = activity.clone();
    let caption = move || {
        vacuum_caption(lang(), caption_activity.as_deref(), caption_fan.as_deref())
            .map(|c| view! { <span class="vacuum__caption">{c}</span> })
    };
    let trailing = battery_view.map(|b| b.into_any());

    let pending = sender.pending(&entity.id);
    let on_click = open_entity(&entity.id);
    let picture_entity = entity.clone();
    view! {
        <CardFrame
            entity=entity
            on_click=on_click
            pending=pending
            trailing=trailing.unwrap_or_else(|| ().into_any())
            wide=!in_sheet
        >
            <div class="vacuum">
                <div class="vacuum__main">
                    {state_line.map(|s| view! { <p class="card__state">{move || s.get()}</p> })}
                    {sentence}
                    <div class="vacuum__buttons">{primary_view}{home_view}</div>
                    {secondary.map(|s| view! { <div class="card__controls vacuum__actions">{s}</div> })}
                    {fan_select}
                    {buttons_view}
                    {map_view}
                </div>
                <div class="vacuum__picture">
                    <LivePicture entity=picture_entity />
                    {caption}
                </div>
            </div>
        </CardFrame>
    }
}

#[cfg(test)]
mod tests {
    use super::{action_label, button_label, device_buttons, map_moves, map_of, primary_action};
    use crate::i18n::Lang;
    use nidoo_api::EntityView;
    use nidoo_core::model::{
        Capabilities, EntityCategory, EntityState, Kind, StateValue, UiOverride,
    };

    fn view(id: &str, kind: Kind, device: Option<&str>) -> EntityView {
        EntityView {
            id: id.into(),
            device_id: device.map(Into::into),
            name: format!("Robot {id}"),
            device_name: None,
            label: Some(id.into()),
            kind,
            component: kind.component().to_string(),
            protocol_kind: kind,
            device_class: None,
            unit: None,
            icon: None,
            category: EntityCategory::Primary,
            enabled_by_default: true,
            area: "salon".into(),
            part_of: None,
            capabilities: Capabilities::default(),
            ui: UiOverride::default(),
            state: EntityState {
                value: StateValue::Unknown,
                ..Default::default()
            },
        }
    }

    #[test]
    fn button_label_is_its_own_name_unless_renamed() {
        let mut b = view("Clean kitchen", Kind::Button, Some("robo"));
        assert_eq!(button_label(&b), "Clean kitchen");
        b.ui.name = Some("Cuisine".into());
        b.name = "Cuisine".into();
        assert_eq!(button_label(&b), "Cuisine");
        b.ui.name = None;
        b.label = None;
        b.name = "Roborock".into();
        assert_eq!(button_label(&b), "Roborock");
    }

    #[test]
    fn device_buttons_are_the_shown_buttons_of_the_device() {
        let vac = view("vac", Kind::Vacuum, Some("robo"));
        let office = view("Clean office", Kind::Button, Some("robo"));
        let kitchen = view("Clean kitchen", Kind::Button, Some("robo"));
        let mut config = view("Reset filter", Kind::Button, Some("robo"));
        config.category = EntityCategory::Config;
        let mut hidden = view("Hidden", Kind::Button, Some("robo"));
        hidden.ui.hidden = true;
        let mut disabled = view("Disabled", Kind::Button, Some("robo"));
        disabled.enabled_by_default = false;
        let other = view("Clean garage", Kind::Button, Some("other"));
        let switch = view("Do not disturb", Kind::Switch, Some("robo"));
        let all = [
            office,
            kitchen,
            config,
            hidden,
            disabled,
            other,
            switch,
            vac.clone(),
        ];
        let ids: Vec<String> = device_buttons(&vac, &all)
            .into_iter()
            .map(|b| b.id)
            .collect();
        assert_eq!(ids, ["Clean kitchen", "Clean office"]);

        let loose = view("vac", Kind::Vacuum, None);
        assert!(
            device_buttons(&loose, &all).is_empty(),
            "no device, no siblings"
        );
    }

    #[test]
    fn map_is_a_picture_folded_into_the_vacuum() {
        let mut map = view("map", Kind::Generic, Some("robo"));
        map.component = "image".into();
        let mut sensor = view("moving", Kind::Sensor, Some("robo"));
        sensor.part_of = Some("vac".into());
        assert_eq!(map_of("vac", [&sensor, &map]), None, "not folded yet");
        map.part_of = Some("vac".into());
        assert_eq!(map_of("vac", [&sensor, &map]).as_deref(), Some("map"));
        let mut camera = view("cam", Kind::Generic, Some("robo"));
        camera.component = "camera".into();
        camera.part_of = Some("vac".into());
        assert_eq!(map_of("vac", [&camera]).as_deref(), Some("cam"));
        assert_eq!(map_of("other", [&camera]), None);
    }

    #[test]
    fn the_map_moves_while_cleaning_or_returning() {
        assert!(map_moves(Some("cleaning")));
        assert!(map_moves(Some("returning")));
        assert!(!map_moves(Some("docked")));
        assert!(!map_moves(Some("paused")));
        assert!(!map_moves(None));
    }

    #[test]
    fn short_action_labels() {
        let en = Lang::En;
        assert_eq!(action_label(en, "return_to_base"), "Dock");
        assert_eq!(action_label(en, "clean_spot"), "Spot");
        assert_eq!(action_label(en, "locate"), "Locate");
        assert_eq!(action_label(en, "start"), "Start");
        assert_eq!(action_label(en, "pause"), "Pause");
        assert_eq!(action_label(en, "stop"), "Stop");
        assert_eq!(action_label(en, "custom_thing"), "Custom thing");
        assert_eq!(action_label(Lang::Fr, "return_to_base"), "Retour à la base");
        assert_eq!(action_label(Lang::Fr, "locate"), "Localiser");
        assert_eq!(action_label(Lang::Fr, "start"), "Démarrer");
    }

    #[test]
    fn primary_follows_the_activity() {
        let en = Lang::En;
        let both = vec!["start".to_owned(), "pause".to_owned()];
        assert_eq!(
            primary_action(en, Some("docked"), &both),
            Some(("start", "Start".into()))
        );
        assert_eq!(
            primary_action(en, None, &both),
            Some(("start", "Start".into()))
        );
        assert_eq!(
            primary_action(en, Some("cleaning"), &both),
            Some(("pause", "Pause".into()))
        );
        assert_eq!(
            primary_action(en, Some("paused"), &both),
            Some(("start", "Resume".into()))
        );
        assert_eq!(
            primary_action(Lang::Fr, Some("docked"), &both),
            Some(("start", "Démarrer".into()))
        );
        let start_only = vec!["start".to_owned()];
        assert_eq!(
            primary_action(en, Some("cleaning"), &start_only),
            Some(("start", "Start".into()))
        );
        assert_eq!(
            primary_action(en, Some("docked"), &["locate".to_owned()]),
            None
        );
    }
}
