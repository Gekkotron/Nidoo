//! Settings → Alarm: the native alarm's sensors, sirens, remotes, presence and timing behind
//! one Save, plus the pure helpers the Security hero, the settings list and the device sheet
//! share.

use std::collections::BTreeSet;

use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use nidoo_alarm::doc::{
    AlarmSettings, ArmMode, Entry, RemoteAction, SensorKind, SensorRule, Siren,
};
#[cfg(test)]
use nidoo_alarm::doc::{MqttSiren, Remote, default_sensor, default_signals};
use nidoo_alarm::view::AlarmView;
use nidoo_api::EntityView;
use nidoo_core::model::Kind;

use crate::api::alarm as api;
use crate::components::toast::Toasts;
use crate::format::entity_title;
use crate::house::House;
use crate::i18n::{AlarmText, Lang, alarm_text, use_lang};

mod fields;
mod presence;
mod remotes;
mod sensors;
mod sirens;

pub(crate) use fields::SwitchRow;
use presence::{PresenceSection, TimingSection};
use remotes::RemotesSection;
use sensors::SensorsSection;
use sirens::SirensSection;

/// What `device_class` says about a binary sensor the alarm can watch.
fn sensor_kind_of(device_class: Option<&str>) -> Option<SensorKind> {
    match device_class? {
        "door" | "window" | "opening" | "garage_door" => Some(SensorKind::Opening),
        "motion" | "occupancy" | "presence" => Some(SensorKind::Motion),
        _ => None,
    }
}

/// The binary sensors the alarm could watch, with the kind their `device_class` implies. The
/// ones already in `listed` are left out.
pub fn sensor_candidates(
    entities: &[EntityView],
    listed: &[SensorRule],
) -> Vec<(String, SensorKind)> {
    entities
        .iter()
        .filter(|e| e.kind == Kind::BinarySensor && !listed.iter().any(|r| r.entity == e.id))
        .filter_map(|e| Some((e.id.clone(), sensor_kind_of(e.device_class.as_deref())?)))
        .collect()
}

/// Whether the alarm can watch `e`: a binary sensor whose `device_class` is an opening or motion.
fn is_alarm_sensor(e: &EntityView) -> bool {
    e.kind == Kind::BinarySensor && sensor_kind_of(e.device_class.as_deref()).is_some()
}

fn mode_text(mode: ArmMode) -> AlarmText {
    match mode {
        ArmMode::Away => AlarmText::ModeAway,
        ArmMode::Home => AlarmText::ModeHome,
        ArmMode::Night => AlarmText::ModeNight,
    }
}

fn modes_text(lang: Lang, modes: &BTreeSet<ArmMode>) -> String {
    modes
        .iter()
        .map(|m| alarm_text(lang, mode_text(*m)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// How `entity` takes part in the alarm, for the device sheet: "In alarm: delayed opening ·
/// away, home, night". `None` when the alarm does not use it.
pub fn alarm_line(settings: &AlarmSettings, entity: &str, lang: Lang) -> Option<String> {
    let t = |k| alarm_text(lang, k);
    let mut roles: Vec<String> = Vec::new();
    if let Some(rule) = settings.sensor(entity) {
        let what = match (rule.kind, rule.entry) {
            (SensorKind::Motion, _) => t(AlarmText::Motion).to_owned(),
            (SensorKind::Opening, entry) => {
                let entry = t(match entry {
                    Entry::Delayed => AlarmText::Delayed,
                    Entry::Instant => AlarmText::Instant,
                });
                // French puts the adjective after the noun.
                if lang == Lang::Fr {
                    format!("{} {entry}", t(AlarmText::Opening))
                } else {
                    format!("{entry} {}", t(AlarmText::Opening))
                }
            }
        };
        roles.push(format!("{what} · {}", modes_text(lang, &rule.modes)));
    }
    if settings
        .sirens
        .iter()
        .any(|s| matches!(s, Siren::Entity { entity: e, .. } if e == entity))
    {
        roles.push(t(AlarmText::RoleSiren).to_owned());
    }
    if settings.remotes.iter().any(|r| r.entity == entity) {
        roles.push(t(AlarmText::RoleRemote).to_owned());
    }
    if settings.presence.trackers.iter().any(|e| e == entity) {
        roles.push(t(AlarmText::RolePresence).to_owned());
    }
    (!roles.is_empty()).then(|| format!("{}{}", t(AlarmText::InAlarm), roles.join(" · ")))
}

/// Minutes and seconds left until `deadline`: "0:27". A deadline in the past reads "0:00".
pub fn countdown_text(deadline: u64, now: u64) -> String {
    let left = deadline.saturating_sub(now);
    format!("{}:{:02}", left / 60, left % 60)
}

/// The Settings list row's status: "Off" while disabled, else the panel state.
pub fn settings_status(view: &AlarmView, lang: Lang) -> String {
    let t = |k| alarm_text(lang, k).to_owned();
    if !view.enabled {
        return t(AlarmText::StatusOff);
    }
    match view.state.as_str() {
        "disarmed" => t(AlarmText::StateDisarmed),
        "arming" => t(AlarmText::StateArming),
        "pending" => t(AlarmText::StatePending),
        "triggered" => t(AlarmText::StateTriggered),
        s if s.starts_with("armed_") => {
            let mode = match s {
                "armed_away" => Some(ArmMode::Away),
                "armed_home" => Some(ArmMode::Home),
                "armed_night" => Some(ArmMode::Night),
                _ => None,
            };
            match mode {
                Some(m) => format!(
                    "{} · {}",
                    alarm_text(lang, AlarmText::StateArmed),
                    alarm_text(lang, mode_text(m))
                ),
                None => t(AlarmText::StateArmed),
            }
        }
        other => other.to_owned(),
    }
}

fn siren_has_chirp(siren: &Siren) -> bool {
    match siren {
        Siren::Entity { chirp_ms, .. } => chirp_ms.is_some(),
        Siren::Mqtt { mqtt } => mqtt.chirp.as_deref().is_some_and(|c| !c.is_empty()),
    }
}

/// A signal name for a new row: the first announced one the remote does not map yet, else a
/// placeholder that is not taken.
fn next_signal(
    announced: &[String],
    taken: &std::collections::BTreeMap<String, RemoteAction>,
) -> String {
    if let Some(name) = announced.iter().find(|n| !taken.contains_key(*n)) {
        return name.clone();
    }
    let mut name = "signal".to_owned();
    let mut n = 2;
    while taken.contains_key(&name) {
        name = format!("signal{n}");
        n += 1;
    }
    name
}

fn action_text(a: RemoteAction) -> AlarmText {
    match a {
        RemoteAction::Away => AlarmText::ActionAway,
        RemoteAction::Home => AlarmText::ActionHome,
        RemoteAction::Night => AlarmText::ActionNight,
        RemoteAction::Disarm => AlarmText::ActionDisarm,
        RemoteAction::Sos => AlarmText::ActionSos,
    }
}

const ACTIONS: [(RemoteAction, &str); 5] = [
    (RemoteAction::Away, "away"),
    (RemoteAction::Home, "home"),
    (RemoteAction::Night, "night"),
    (RemoteAction::Disarm, "disarm"),
    (RemoteAction::Sos, "sos"),
];

fn action_from_key(key: &str) -> Option<RemoteAction> {
    ACTIONS.iter().find(|(_, k)| *k == key).map(|(a, _)| *a)
}

/// The settings to save: each field from `draft` when it was edited (differs from `base`, the
/// copy the edits started from), else from `latest`, so a change made elsewhere meanwhile is not
/// undone.
pub fn merge(base: &AlarmSettings, draft: &AlarmSettings, latest: &AlarmSettings) -> AlarmSettings {
    fn pick<T: Clone + PartialEq>(base: &T, draft: &T, latest: &T) -> T {
        if draft != base {
            draft.clone()
        } else {
            latest.clone()
        }
    }
    AlarmSettings {
        enabled: pick(&base.enabled, &draft.enabled, &latest.enabled),
        entry_delay_s: pick(
            &base.entry_delay_s,
            &draft.entry_delay_s,
            &latest.entry_delay_s,
        ),
        exit_delay_s: pick(
            &base.exit_delay_s,
            &draft.exit_delay_s,
            &latest.exit_delay_s,
        ),
        siren_s: pick(&base.siren_s, &draft.siren_s, &latest.siren_s),
        motion: pick(&base.motion, &draft.motion, &latest.motion),
        sensors: pick(&base.sensors, &draft.sensors, &latest.sensors),
        sirens: pick(&base.sirens, &draft.sirens, &latest.sirens),
        remotes: pick(&base.remotes, &draft.remotes, &latest.remotes),
        presence: pick(&base.presence, &draft.presence, &latest.presence),
    }
}

type Draft = RwSignal<AlarmSettings>;
/// The title of `id`, or the id itself when the house no longer has it.
fn label_of(house: House, lang: Lang, id: &str) -> String {
    house
        .entities
        .with(|m| m.get(id).map(|e| entity_title(lang, e)))
        .unwrap_or_else(|| id.to_owned())
}

/// The Settings → Alarm page.
#[component]
pub fn AlarmSettingsPage() -> impl IntoView {
    let house = expect_context::<House>();
    let lang = use_lang();
    let t = move |k: AlarmText| alarm_text(lang(), k);

    let view_sig = RwSignal::new(None::<AlarmView>);
    let failed = RwSignal::new(None::<String>);
    let draft: Draft = RwSignal::new(AlarmSettings::default());
    // The copy the edits started from, to tell edited fields from untouched ones on Save.
    let base = RwSignal::new(AlarmSettings::default());
    let error = RwSignal::new(None::<String>);
    let saving = RwSignal::new(false);

    let reload = move || {
        spawn_local(async move {
            match api::get_alarm().await {
                Ok(v) => {
                    failed.try_set(None);
                    view_sig.try_set(Some(v));
                }
                Err(e) => {
                    failed.try_set(Some(e.error));
                }
            }
        });
    };
    // Refetch on mount and whenever the hub says the alarm changed.
    Effect::new(move |_| {
        house.alarm_rev.track();
        reload();
    });
    // A change from elsewhere (another tab, the MCP, our own save) refills the form, unless
    // there are edits in progress.
    Effect::new(move |_| {
        let Some(fresh) = view_sig.with(|v| v.as_ref().map(|v| v.settings.clone())) else {
            return;
        };
        if draft.get_untracked() == base.get_untracked() {
            draft.set(fresh.clone());
            base.set(fresh);
        }
    });

    let saved_sirens = Signal::derive(move || {
        view_sig.with(|v| {
            v.as_ref()
                .map(|v| v.settings.sirens.clone())
                .unwrap_or_default()
        })
    });
    let toasts = use_context::<Toasts>();
    let save = move |_| {
        let Some(latest) = view_sig.with_untracked(|v| v.as_ref().map(|v| v.settings.clone()))
        else {
            return;
        };
        let merged = merge(&base.get_untracked(), &draft.get_untracked(), &latest);
        error.set(None);
        saving.set(true);
        spawn_local(async move {
            match api::put_alarm_settings(&merged).await {
                Ok(()) => {
                    draft.try_set(merged.clone());
                    base.try_set(merged);
                    if let Some(toasts) = toasts {
                        toasts.push(alarm_text(lang(), AlarmText::Saved));
                    }
                    reload();
                }
                Err(e) => {
                    error.try_set(Some(e.error));
                }
            }
            saving.try_set(false);
        });
    };

    view! {
        <div class="alarm-settings">
            {move || failed.get().map(|e| view! { <p class="home-settings__error">{e}</p> })}
            <Show
                when=move || view_sig.with(Option::is_some)
                fallback=move || view! { <p class="settings__hint">{t(AlarmText::Loading)}</p> }
            >
                {move || {
                    view_sig
                        .with(|v| v.as_ref().and_then(|v| v.settings_invalid.clone()))
                        .map(|reason| {
                            view! {
                                <p class="home-settings__error">
                                    {format!("{}: {reason}", t(AlarmText::LastRefused))}
                                </p>
                            }
                        })
                }}
                {move || {
                    let warnings = view_sig
                        .with(|v| v.as_ref().map(|v| v.warnings.clone()).unwrap_or_default());
                    (!warnings.is_empty())
                        .then(|| {
                            view! {
                                <p class="settings__hint">
                                    {format!("{}: {}", t(AlarmText::Warnings), warnings.join(", "))}
                                </p>
                            }
                        })
                }}
                <section class="sheet__panel alarm-section">
                    <SwitchRow
                        label=Signal::derive(move || t(AlarmText::EnableLabel).to_owned())
                        on=Signal::derive(move || draft.with(|d| d.enabled))
                        on_toggle=Callback::new(move |v| draft.update(|d| d.enabled = v))
                    />
                    <p class="settings__hint">{move || t(AlarmText::EnableHint)}</p>
                </section>
                <SensorsSection draft=draft house=house />
                <SirensSection draft=draft house=house saved=saved_sirens />
                <RemotesSection draft=draft house=house />
                <PresenceSection draft=draft house=house />
                <TimingSection draft=draft />
                <div class="alarm-settings__save">
                    {move || error.get().map(|e| view! { <p class="home-settings__error">{e}</p> })}
                    <button
                        type="button"
                        class="chip home-settings__save"
                        prop:disabled=move || saving.get()
                        on:click=save
                    >
                        {move || t(AlarmText::Save)}
                    </button>
                </div>
            </Show>
        </div>
    }
}

/// The device sheet's read-only "In alarm: …" line, linking to the alarm page; nothing for an
/// entity the alarm does not use.
#[component]
pub fn AlarmRoleLine(id: String) -> impl IntoView {
    let house = expect_context::<House>();
    let lang = use_lang();
    let settings = RwSignal::new(None::<AlarmSettings>);
    Effect::new(move |_| {
        house.alarm_rev.track();
        spawn_local(async move {
            if let Ok(v) = api::get_alarm().await {
                settings.try_set(Some(v.settings));
            }
        });
    });
    view! {
        {move || {
            settings
                .with(|s| s.as_ref().and_then(|s| alarm_line(s, &id, lang())))
                .map(|line| {
                    view! {
                        <p class="override__alarm">
                            <A href="/settings/alarm">{line}</A>
                        </p>
                    }
                })
        }}
    }
}

#[cfg(test)]
mod tests;
