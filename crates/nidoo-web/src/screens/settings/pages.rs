use super::snippets::*;
use super::widgets::*;
use super::{VERSION, connection_word, pending_updates};
use crate::energy_view::energy_view;
use crate::house::House;
use crate::i18n::devices::availability_text;
use crate::i18n::settings::{SettingsText as T, settings_text};
use crate::i18n::setup::{SetupText, setup_text};
use crate::i18n::{Lang, use_lang};
use crate::screens::energy_preview::EnergyPreview;
use crate::screens::entity_sheet::availability_class;
use crate::setup::connection::{DatabaseForm, MqttForm};
use crate::setup::discovery::DiscoveryForm;
use crate::setup::services::basic::WeatherForm;
use crate::setup::services::keys::{FrigateForm, HomeAssistantForm, PushForm, SolcastForm};
use crate::setup::welcome::LocationForm;
use leptos::prelude::*;
use leptos_router::components::A;
use nidoo_api::ConnectionStatus;

/// The home's place, edited with the wizard's form. A running hub restarts on every save, so
/// the overlay reloads this page and `on_saved` has nothing to do.
#[component]
pub(super) fn LocationPage() -> impl IntoView {
    let lang = use_lang();
    let status = load_status();
    view! {
        <section class="sheet__panel">
            {move || {
                status
                    .get()
                    .map(|loaded| match loaded {
                        Ok(s) => {
                            view! {
                                <LocationForm
                                    initial=s.location
                                    applying_target="/settings/location".to_owned()
                                    on_saved=|_| {}
                                />
                            }
                                .into_any()
                        }
                        Err(e) => load_failed(lang(), e).into_any(),
                    })
            }}
        </section>
    }
}

/// The weather switch and refresh interval, edited with the wizard's form.
#[component]
pub(super) fn WeatherPage() -> impl IntoView {
    view! {
        <section class="sheet__panel">
            <WeatherForm applying_target="/settings/weather".to_owned() />
        </section>
    }
}

/// The Solcast forecast, edited with the wizard's form.
#[component]
pub(super) fn SolarPage() -> impl IntoView {
    view! {
        <section class="sheet__panel">
            <SolcastForm applying_target="/settings/solar-forecast".to_owned() />
        </section>
    }
}

/// The Frigate connection, edited with the wizard's form.
#[component]
pub(super) fn CamerasPage() -> impl IntoView {
    view! {
        <section class="sheet__panel">
            <FrigateForm applying_target="/settings/cameras".to_owned() />
        </section>
    }
}

/// The Home Assistant bridge, edited with the wizard's form.
#[component]
pub(super) fn HomeAssistantPage() -> impl IntoView {
    view! {
        <section class="sheet__panel">
            <HomeAssistantForm applying_target="/settings/home-assistant".to_owned() />
        </section>
    }
}

/// The push service-account key, edited with the wizard's form.
#[component]
pub(super) fn PushPage() -> impl IntoView {
    view! {
        <section class="sheet__panel">
            <PushForm applying_target="/settings/push-notifications".to_owned() />
        </section>
    }
}

/// The database connection, edited with the wizard's form.
#[component]
pub(super) fn DatabasePage() -> impl IntoView {
    let lang = use_lang();
    let status = load_status();
    view! {
        <section class="sheet__panel">
            {move || {
                status
                    .get()
                    .map(|loaded| match loaded {
                        Ok(s) => {
                            view! {
                                <DatabaseForm
                                    initial=s.database
                                    applying_target="/settings/database".to_owned()
                                    on_saved=|_| {}
                                />
                            }
                                .into_any()
                        }
                        Err(e) => load_failed(lang(), e).into_any(),
                    })
            }}
        </section>
    }
}

#[component]
pub(super) fn AppearancePage() -> impl IntoView {
    let house = expect_context::<House>();
    let lang = use_lang();
    view! {
        <Panel title=T::Theme>
            <ThemeSwitch />
            <p class="settings__hint">{move || settings_text(lang(), T::ThemeHint)}</p>
        </Panel>
        <Panel title=T::EnergyView>
            <EnergyViewSwitch />
            <EnergyPreview view=Signal::derive(move || energy_view(house)) />
            <p class="settings__hint">{move || settings_text(lang(), T::EnergyViewHint)}</p>
        </Panel>
    }
}

/// The Zigbee2MQTT sub-page: the bridge, the discovery prefixes, the firmware updates waiting,
/// the counts and the way to the devices list.
#[component]
pub fn ZigbeePage() -> impl IntoView {
    let house = expect_context::<House>();
    let lang = use_lang();
    let bridge = house.bridge;
    let primary = move || {
        house
            .areas
            .with(|areas| areas.iter().map(|a| a.primary_count).sum::<usize>())
    };
    view! {
        <Panel title=T::Bridge>
            <dl class="sheet__rows">
                <Row
                    label=T::Version
                    value=move || bridge.with(|b| b.version.clone().unwrap_or_else(|| DASH.to_owned()))
                />
                <Row
                    label=T::Coordinator
                    value=move || {
                        bridge.with(|b| b.coordinator.clone().unwrap_or_else(|| DASH.to_owned()))
                    }
                />
                <Row
                    label=T::PermitJoin
                    value=move || yes_no(lang(), bridge.with(|b| b.permit_join))
                />
                <div class="sheet__row">
                    <dt>{move || settings_text(lang(), T::State)}</dt>
                    <dd>
                        <span class="settings__state">
                            <span class=move || availability_class(bridge.with(|b| b.state))></span>
                            {move || availability_text(lang(), bridge.with(|b| b.state))}
                        </span>
                    </dd>
                </div>
            </dl>
        </Panel>
        <section class="sheet__panel">
            <h2 class="sheet__heading">{move || setup_text(lang(), SetupText::DiscoveryTitle)}</h2>
            <DiscoveryForm applying_target="/settings/zigbee2mqtt".to_owned() />
        </section>
        <Panel title=T::UpdatesAvailable>
            {move || {
                let pending = house.devices.with(|ds| pending_updates(ds));
                if pending.is_empty() {
                    view! {
                        <p class="settings__empty">{move || settings_text(lang(), T::AllUpToDate)}</p>
                    }
                        .into_any()
                } else {
                    view! {
                        <ul class="settings__updates">
                            {pending
                                .into_iter()
                                .map(|(d, u)| {
                                    view! {
                                        <li>
                                            <A href="/devices">{d.friendly_name.clone()}</A>
                                            <span>
                                                {format!(
                                                    "{} → {}",
                                                    u.installed.unwrap_or_default(),
                                                    u.latest.unwrap_or_default(),
                                                )}
                                            </span>
                                        </li>
                                    }
                                })
                                .collect_view()}
                        </ul>
                    }
                        .into_any()
                }
            }}
        </Panel>
        <Panel title=T::Counts>
            <dl class="sheet__rows">
                <Row label=T::Devices value=move || house.devices.with(Vec::len).to_string() />
                <Row label=T::Entities value=move || house.entities.with(|m| m.len()).to_string() />
                <Row label=T::PrimaryEntities value=move || primary().to_string() />
                <Row label=T::Areas value=move || house.areas.with(Vec::len).to_string() />
                <Row label=T::IgnoredTopics value=move || house.ignored.with(Vec::len).to_string() />
            </dl>
        </Panel>
        <Panel title=T::Devices>
            <p class="settings__hint">{move || settings_text(lang(), T::DevicesHint)}</p>
            <A href="/devices" attr:class="chip">
                {move || settings_text(lang(), T::OpenZ2mDevices)}
            </A>
        </Panel>
    }
}

#[component]
pub(super) fn BrokerPage() -> impl IntoView {
    let house = expect_context::<House>();
    let lang = use_lang();
    let status = load_status();
    let reason = move || match house.connection.get() {
        ConnectionStatus::Offline { reason } => Some(reason),
        _ => None,
    };
    view! {
        <Panel title=T::Connection>
            <dl class="sheet__rows">
                <Row
                    label=T::Status
                    value=move || house.connection.with(|c| connection_word(lang(), c))
                />
                {move || {
                    reason()
                        .map(|r| {
                            view! { <Row label=T::Reason value=r /> }
                        })
                }}
            </dl>
        </Panel>
        <section class="sheet__panel">
            {move || {
                status
                    .get()
                    .map(|loaded| match loaded {
                        Ok(s) => {
                            view! {
                                <MqttForm
                                    initial=s.mqtt
                                    applying_target="/settings/broker".to_owned()
                                    on_saved=|_| {}
                                />
                            }
                                .into_any()
                        }
                        Err(e) => load_failed(lang(), e).into_any(),
                    })
            }}
        </section>
    }
}

#[component]
pub(super) fn McpPage() -> impl IntoView {
    let lang = use_lang();
    let origin = origin();
    let endpoint = format!("{origin}/mcp");
    view! {
        <Panel title=T::Endpoint>
            <Snippet text=endpoint />
            <dl class="sheet__rows">
                <Row
                    label=T::Transport
                    value=move || settings_text(lang(), T::TransportValue).to_owned()
                />
            </dl>
        </Panel>
        <Panel title=T::SetUpAssistant>
            <div class="snippet__list">
                <Snippet title=T::ClaudeCode text=claude_code_snippet(&origin) />
                <Snippet title=T::CodexCli text=codex_snippet(&origin) />
                <Snippet title=T::ClaudeDesktop text=claude_desktop_snippet(&origin) />
            </div>
        </Panel>
    }
}

#[component]
pub(super) fn AboutPage() -> impl IntoView {
    view! {
        <Panel title=T::Hub>
            <dl class="sheet__rows">
                <Row label=T::Product value=settings_text(Lang::En, T::ProductName) />
                <Row label=T::Version value=VERSION />
                <Row label=T::HubOrigin value=origin() />
            </dl>
        </Panel>
    }
}
